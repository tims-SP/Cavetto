//! Preview 1 directory descriptors identify an existing app-relative directory.
//! Reopen from the app capability on every operation, checking both the
//! preopen and the selected child before resolving the guest's relative path.
use super::super::node_files::WasiOpen;
use super::{empty, ioerr, virtual_path, FileTable, TaskResult};
use cap_std::fs::{Dir, MetadataExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Inspect only the output already attached by the operator. Never poll
/// a descriptor number supplied by the guest or block its execution turn.
pub(super) fn output_ready(file: &std::fs::File) -> TaskResult {
    use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
    use std::os::fd::AsFd;

    let mut fds = [PollFd::new(file.as_fd(), PollFlags::POLLOUT)];
    poll(&mut fds, PollTimeout::ZERO).map_err(|e| ioerr(e.into()))?;
    let flags = fds[0].revents().ok_or("EIO: unknown output status")?;
    if flags.contains(PollFlags::POLLNVAL) {
        return Err("EBADF: output unavailable".into());
    }
    if flags.intersects(PollFlags::POLLERR | PollFlags::POLLHUP) {
        return Err("EPIPE: output closed".into());
    }
    empty(json!(flags.contains(PollFlags::POLLOUT)))
}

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

fn relative(value: &Value) -> Result<&str, String> {
    let path = value.as_str().ok_or("EINVAL: WASI path")?;
    if path.is_empty() {
        return Err("ENOENT: empty WASI path".into());
    }
    if path.starts_with('/') {
        return Err("EACCES: absolute WASI path".into());
    }
    // Validate before canonicalization or using a second operand to a
    // provider operation. Neither path may restart at the app root.
    virtual_path(path)?;
    Ok(path)
}

fn lookup(dir: &Dir, path: &str, follow: &Value) -> Result<Value, String> {
    if !follow.as_bool().ok_or("EINVAL: WASI lookup flags")? {
        return Ok(json!(path));
    }
    let resolved = dir.canonicalize(path).map_err(ioerr)?;
    let text = resolved.to_str().ok_or("EINVAL: WASI path encoding")?;
    Ok(json!(text))
}

fn child(base: &Dir, prefix: &Path, args: &Value) -> Result<Dir, String> {
    let current = absolute(&args[0])?;
    let suffix = if prefix == Path::new(".") {
        current.as_path()
    } else {
        current
            .strip_prefix(prefix)
            .map_err(|_| "EACCES: outside WASI preopen")?
    };
    let suffix = if suffix.as_os_str().is_empty() {
        Path::new(".")
    } else {
        suffix
    };
    checked_dir(base, suffix, &args[1], &args[2])
}

pub(super) struct Bound {
    pub(super) dir: Dir,
    pub(super) destination: Option<Dir>,
    pub(super) op: &'static str,
    pub(super) request: Value,
}

/// Arguments start with the current virtual path, device and inode, then
/// a relative guest path and the original preopen's {path,dev,ino}.
/// Translate only the allowed nonrecursive operations to the existing provider.
pub(super) fn bind(app: &Dir, name: &str, args: &Value) -> Result<Bound, String> {
    let root = &args[4];
    let prefix = absolute(&root["path"])?;
    let base = checked_dir(app, &prefix, &root["dev"], &root["ino"])?;
    let dir = child(&base, &prefix, args)?;
    let path = relative(&args[3])?;
    let mut destination = None;
    // The common file_path check still runs on the translated argument.
    let (op, request) = match name {
        "stat" => {
            let follow = args[5].as_bool().ok_or("EINVAL: WASI lookup flags")?;
            (
                if follow { "fs.stat" } else { "fs.lstat" },
                json!([path, true]),
            )
        }
        "open" => (
            "fs.wasi.open",
            json!([path, args[0], args[5], args[6], args[7], args[8]]),
        ),
        "rename" | "link" => {
            // Reopen both directories beneath the very same checked preopen.
            // The transfer uses these handles, never a concatenated path.
            let other = &args[5];
            if &other[4] != root {
                return Err("EACCES: different WASI preopen".into());
            }
            destination = Some(child(&base, &prefix, other)?);
            let target = relative(&other[3])?;
            if name == "link" {
                let source = lookup(&dir, path, &args[6])?;
                ("fs.link", json!([source, target]))
            } else {
                ("fs.rename", json!([path, target]))
            }
        }
        "symlink" => ("fs.symlink", json!([path, relative(&args[5])?])),
        "times" if Path::new(path) == Path::new(".") => {
            // A preopen is an authority boundary, including when opened
            // again as ".". Only a verified child may change its own times.
            if args[1] == root["dev"] && args[2] == root["ino"] {
                return Err("ENOTSUP: cannot change WASI root metadata".into());
            }
            args[8].as_bool().ok_or("EINVAL: WASI lookup flags")?;
            ("fs.wasi.subdirTimes", json!([path, args[5], args[6], args[7]]))
        }
        "times" => {
            let target = lookup(&dir, path, &args[8])?;
            let op = if args[8].as_bool() == Some(true) {
                "fs.utimes"
            } else {
                "fs.lutimes"
            };
            (op, json!([target, args[5], args[6], args[7]]))
        }
        "readlink" => ("fs.readlink", json!([path])),
        "mkdir" => ("fs.mkdir", json!([path, false, 0o700])),
        "rmdir" => ("fs.rmdir", json!([path, false])),
        "unlink" => ("fs.unlink", json!([path])),
        "readdir" if path == "." => ("fs.readdir", json!([path, false])),
        "sync" if path == "." => ("fs.wasi.sync", json!([path])),
        "advise" if path == "." => ("fs.wasi.advise", json!([path, args[5], args[6], args[7]])),
        _ => return Err("ENOTSUP: WASI directory operation".into()),
    };
    Ok(Bound {
        dir,
        destination,
        op,
        request,
    })
}

/// uvwasi converts explicit, current and omitted times to whole seconds
/// before passing them to libuv. Use the same metadata that the provider
/// checks against its pinned file, including for a non-followed symlink.
pub(super) fn times(args: &Value, meta: &cap_std::fs::Metadata) -> Result<Value, String> {
    let flags = args[3]
        .as_u64()
        .filter(|f| *f <= 15 && f & 3 != 3 && f & 12 != 12)
        .ok_or("EINVAL: WASI timestamp flags")?;
    let now = if flags & 10 != 0 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "EIO: WASI wall clock")?
            .as_secs() as i64
    } else {
        0
    };
    let seconds = |value: &Value, mode: u64, previous: i64| -> Result<i64, String> {
        let ns = value
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or("EINVAL: WASI timestamp")?;
        Ok(match mode & 3 {
            1 => (ns / 1_000_000_000) as i64,
            2 => now,
            _ => previous,
        })
    };
    let access = seconds(&args[1], flags, meta.atime())?;
    let modification = seconds(&args[2], flags >> 2, meta.mtime())?;
    Ok(json!([args[0], access, modification]))
}

/// The preview1 adapter checks guest rights and owns guest descriptors.
/// Only regular files consume persistent native slots. Directory identities
/// are revalidated by bind(), including before opening a grandchild.
pub(super) fn open(files: &FileTable, dir: &Dir, path: &Path, args: &Value) -> TaskResult {
    let follow = args[2].as_bool().ok_or("EINVAL: WASI lookup flags")?;
    let flags = args[3]
        .as_u64()
        .filter(|n| *n <= 15)
        .ok_or("EINVAL: WASI open flags")?;
    let rights = args[4]
        .as_u64()
        .filter(|n| *n <= u32::MAX as u64)
        .ok_or("EINVAL: WASI rights")?;
    let fdflags = args[5]
        .as_u64()
        .filter(|n| *n <= 31)
        .ok_or("EINVAL: WASI descriptor flags")?;
    let create = flags & 1 != 0;
    // file_path normalizes both trailing separators and a final dot.
    // Keep the guest's directory requirement before admitting a regular file.
    let directory = flags & 2 != 0
        || args[0]
            .as_str()
            .is_some_and(|p| p.ends_with('/') || p.ends_with("/."));
    let exclusive = create && flags & 4 != 0;
    let truncate = flags & 8 != 0;
    let append = fdflags & 1 != 0;
    let metadata = if follow {
        dir.metadata(path)
    } else {
        dir.symlink_metadata(path)
    };
    match metadata {
        Ok(_) if exclusive => return Err("EEXIST: WASI path exists".into()),
        Ok(m) if m.file_type().is_symlink() => return Err("ELOOP: final symbolic link".into()),
        Ok(m) if m.is_dir() => {
            if create || truncate || append {
                return Err("EISDIR: WASI directory".into());
            }
            let resolved = dir.canonicalize(path).map_err(ioerr)?;
            if resolved.is_absolute() {
                return Err("EACCES: absolute WASI directory".into());
            }
            let suffix = virtual_path(resolved.to_str().ok_or("EINVAL: WASI directory encoding")?)?;
            let dev = json!(m.dev().to_string());
            let ino = json!(m.ino().to_string());
            // A lookup and canonicalization can observe different targets.
            // Check the exact suffix used to construct the guest descriptor.
            let _verified = checked_dir(dir, &suffix, &dev, &ino)?;
            let mut child = PathBuf::from("/");
            for part in absolute(&args[1])?.components().chain(suffix.components()) {
                if let std::path::Component::Normal(name) = part {
                    child.push(name);
                }
            }
            let path = child.to_str().ok_or("EINVAL: WASI directory encoding")?;
            return empty(json!({"directory": {
                "path":path, "dev":dev, "ino":ino
            }}));
        }
        Ok(_) if directory => return Err("ENOTDIR: WASI directory required".into()),
        Err(e) if !create || directory || e.kind() != std::io::ErrorKind::NotFound => {
            return Err(ioerr(e))
        }
        _ => {}
    }

    // Translate to the same virtual flags accepted by fs.fd.open. Never
    // forward guest integers as host O_* bits.
    let read = rights & (2 | 16384) != 0;
    let write = rights & (1 | 64 | 256 | 4194304) != 0;
    let mut bits: u64 = match (read, write) {
        (true, true) => 2,
        (false, true) => 1,
        _ => 0,
    };
    if create {
        bits |= 64;
    }
    if exclusive {
        bits |= 128;
    }
    if truncate {
        bits |= 512;
    }
    if append {
        bits |= 1024;
    }
    if fdflags & 24 != 0 {
        bits |= 1052672;
    } else if fdflags & 2 != 0 {
        bits |= 4096;
    }
    let mode = WasiOpen {
        no_follow: !follow,
        nonblock: fdflags & 4 != 0,
    };
    let result = files.open(dir, &args[0], &json!(bits), &json!(0o600), Some(mode))?;
    empty(json!({"file": result.value}))
}
