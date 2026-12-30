//! Bounded native filesystem/DNS jobs. The Node layer never receives a real
//! host path or a raw directory descriptor. Admission and result delivery use
//! the same generation Permission Engine as TCP.
mod codec_stream;
#[cfg(target_os = "linux")]
mod copy_file;
mod links;
pub(crate) mod sqlite;
mod transcode;
#[cfg(target_os = "linux")]
mod wasi;
mod web_codec;
use super::node_crypto::CryptoLease;
use super::node_files::FileTable;
use super::node_io::{Metrics, Wake};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use cavetto_capability_gateway::DynamicPermissionEngine;
use cavetto_evidence_store::ExecutionContext;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::UNIX_EPOCH,
};
use tokio::runtime::Handle;

pub const FS_CAPABILITY: &str = "storage.app.files";
pub const DNS_CAPABILITY: &str = "network.dns.lookup";
pub(super) use super::node_binary::{body, empty, ResultData, TaskResult, MAX_BINARY};
const MAX_TASKS: usize = 8;
const CHILD_OUTPUT_LIMIT: u64 = 262144;
const MAX_CRYPTO_TASKS: usize = 4096;
const MAX_CRYPTO_BYTES: usize = 32 * 1024 * 1024;
const CRYPTO: &str = "compute.crypto";
const SQLITE: &str = "compute.sqlite";
const HISTOGRAM: &str = "compute.histogram";
const TRANSCODE: &str = "compute.transcode";
const CODEC: &str = "compute.zlib";
const FILE_CLEANUP: &str = "storage.app.files.cleanup";
type Scope = (String, Option<String>);
pub(super) fn ioerr(e: std::io::Error) -> String {
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::ELOOP) {
        return "ELOOP: too many symbolic links".into();
    }
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::EBADF) {
        return "EBADF: bad file descriptor".into();
    }
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => "ENOENT",
        std::io::ErrorKind::PermissionDenied => "EACCES",
        std::io::ErrorKind::AlreadyExists => "EEXIST",
        std::io::ErrorKind::InvalidInput => "EINVAL",
        std::io::ErrorKind::IsADirectory => "EISDIR",
        std::io::ErrorKind::NotADirectory => "ENOTDIR",
        std::io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        std::io::ErrorKind::Interrupted => "EINTR",
        std::io::ErrorKind::BrokenPipe => "EPIPE",
        std::io::ErrorKind::NotSeekable => "ESPIPE",
        std::io::ErrorKind::WouldBlock => "EAGAIN",
        _ => "EIO",
    };
    // Don't expose real host paths (including paths inside OS error messages).
    format!("{code}: filesystem operation failed")
}

// Keep transient removal failures distinct from an authorization denial.
fn removal_error(error: std::io::Error) -> String {
    #[cfg(target_os = "linux")]
    match error.raw_os_error() {
        Some(libc::EBUSY) => return "EBUSY: entry busy".into(),
        Some(libc::EMFILE) => return "EMFILE: descriptor limit".into(),
        Some(libc::ENFILE) => return "ENFILE: system file limit".into(),
        Some(libc::EPERM) => return "EPERM: operation not permitted".into(),
        _ => {}
    }
    ioerr(error)
}

#[cfg(target_os = "linux")]
fn verify_removal(meta: &cap_std::fs::Metadata, expected: &Value) -> Result<(), String> {
    use cap_std::fs::MetadataExt;
    if !expected.is_null()
        && (expected[0].as_str() != Some(meta.dev().to_string().as_str())
            || expected[1].as_str() != Some(meta.ino().to_string().as_str()))
    {
        return Err("EACCES: removal target changed".into());
    }
    Ok(())
}

pub(super) fn virtual_path(s: &str) -> Result<PathBuf, String> {
    if s.contains(['\\', ':', '\0']) {
        return Err("EACCES: invalid virtual path".into());
    }
    checked_components(Path::new(s.trim_start_matches('/')))
}

// Component iteration discards a trailing slash or dot. Neither may turn a
// request for a directory into permission to open or truncate a regular file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PathSuffix {
    None,
    Slash,
    Dot,
}

impl PathSuffix {
    fn from_bytes(path: &[u8]) -> Self {
        if !cfg!(target_os = "linux") {
            return Self::None;
        }
        let end = path.iter().rposition(|b| *b != b'/').map_or(0, |i| i + 1);
        if path[..end].ends_with(b"/.") {
            Self::Dot
        } else if end < path.len() {
            Self::Slash
        } else {
            Self::None
        }
    }

    fn check_type(self, meta: &cap_std::fs::Metadata) -> Result<(), String> {
        if self != Self::None && !meta.is_dir() {
            return Err("ENOTDIR: directory required".into());
        }
        Ok(())
    }

    // Removal and rename operate on the entry itself. Never follow a final
    // symlink to satisfy a slash, or treat "dir/." as permission to move dir.
    fn check_entry(self, meta: &cap_std::fs::Metadata) -> Result<(), String> {
        self.check_type(meta)?;
        if self == Self::Dot {
            return Err("EINVAL: cannot remove or rename a final dot".into());
        }
        Ok(())
    }

    // No link creation API can create a missing directory. Never drop a
    // trailing slash and accidentally install a link at the parent name.
    fn check_link_name(self, dir: &Dir, path: &Path) -> Result<(), String> {
        if self == Self::None {
            return Ok(());
        }
        let meta = dir.symlink_metadata(path).map_err(ioerr)?;
        if self == Self::Dot && !meta.is_dir() {
            return Err("ENOTDIR: directory required".into());
        }
        Err("EEXIST: link destination exists".into())
    }

    pub(super) fn regular_error(self, dir: &Dir, path: &Path, create: bool) -> String {
        if create && self == Self::Slash {
            return "EISDIR: cannot create a file with a trailing slash".into();
        }
        match dir.metadata(path) {
            Ok(m) if m.is_dir() => "EISDIR: illegal operation on a directory".into(),
            Ok(_) => "ENOTDIR: directory required".into(),
            Err(e) => ioerr(e),
        }
    }
}

// A Node Buffer path on Unix need not be UTF-8. Decode it before checking
// components, then use the same capability-relative filesystem as strings.
pub(super) fn file_path(value: &Value) -> Result<(PathBuf, PathSuffix), String> {
    if let Some(path) = value.as_str() {
        if cfg!(target_os = "linux") && path.is_empty() {
            return Err("ENOENT: empty file path".into());
        }
        return Ok((virtual_path(path)?, PathSuffix::from_bytes(path.as_bytes())));
    }
    #[cfg(unix)]
    if let Some(encoded) = value["unixBytes"].as_str() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use std::os::unix::ffi::OsStrExt;
        let bytes = STANDARD.decode(encoded).map_err(|_| "EINVAL: file path")?;
        if cfg!(target_os = "linux") && bytes.is_empty() {
            return Err("ENOENT: empty file path".into());
        }
        if bytes.iter().any(|b| matches!(*b, b'\\' | b':' | 0)) {
            return Err("EACCES: invalid virtual path".into());
        }
        let start = bytes.iter().position(|b| *b != b'/').unwrap_or(bytes.len());
        let path = checked_components(Path::new(std::ffi::OsStr::from_bytes(&bytes[start..])))?;
        return Ok((path, PathSuffix::from_bytes(&bytes)));
    }
    Err("EINVAL: file path".into())
}

fn checked_components(path: &Path) -> Result<PathBuf, String> {
    let mut p = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(n) => {
                let name = n.to_string_lossy();
                let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
                if name.ends_with(['.', ' '])
                    || matches!(
                        stem.as_str(),
                        "CON"
                            | "PRN"
                            | "AUX"
                            | "NUL"
                            | "COM1"
                            | "COM2"
                            | "COM3"
                            | "COM4"
                            | "COM5"
                            | "COM6"
                            | "COM7"
                            | "COM8"
                            | "COM9"
                            | "LPT1"
                            | "LPT2"
                            | "LPT3"
                            | "LPT4"
                            | "LPT5"
                            | "LPT6"
                            | "LPT7"
                            | "LPT8"
                            | "LPT9"
                    )
                {
                    return Err("EACCES: nonportable device path".into());
                }
                p.push(n)
            }
            Component::CurDir => {}
            _ => return Err("EACCES: path escapes app storage".into()),
        }
    }
    if p.as_os_str().is_empty() {
        p.push(".");
    }
    Ok(p)
}
/// Checked regular-file admission for both path and descriptor operations.
pub(super) fn open_regular(
    dir: &Dir,
    path: &Path,
    options: &mut OpenOptions,
) -> Result<cap_std::fs::File, String> {
    open_regular_mode(dir, path, options, SyncMode::None, false, false)
}

pub(super) enum SyncMode {
    None,
    Data,
    All,
}
#[cfg(unix)]
impl SyncMode {
    pub(super) fn open_flags(self, no_follow: bool) -> i32 {
        let sync = match self {
            SyncMode::None => 0,
            #[cfg(any(target_os = "linux", target_os = "android"))]
            SyncMode::Data => libc::O_DSYNC,
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            SyncMode::Data => libc::O_SYNC,
            SyncMode::All => libc::O_SYNC,
        };
        let lookup = if no_follow { libc::O_NOFOLLOW } else { 0 };
        libc::O_NONBLOCK | sync | lookup
    }
}

pub(super) fn open_regular_mode(
    dir: &Dir,
    path: &Path,
    options: &mut OpenOptions,
    synchronous: SyncMode,
    no_follow: bool,
    exclusive: bool,
) -> Result<cap_std::fs::File, String> {
    #[cfg(not(unix))]
    if !matches!(synchronous, SyncMode::None) {
        return Err("ENOTSUP: synchronous flags unavailable".into());
    }
    // Exclusive creation fails on the directory entry itself, even for a
    // dangling link. Keep create_new atomic if a new entry races this check.
    let exclusive_lookup = exclusive && cfg!(target_os = "linux");
    let metadata = if no_follow || exclusive_lookup {
        dir.symlink_metadata(path)
    } else {
        dir.metadata(path)
    };
    match metadata {
        Ok(_) if exclusive_lookup => return Err("EEXIST: file already exists".into()),
        Ok(m) if m.file_type().is_symlink() => return Err("ELOOP: final symbolic link".into()),
        Ok(m) if m.is_dir() => return Err("EISDIR: illegal operation on a directory".into()),
        Ok(m) if !m.is_file() => return Err("ENOTSUP: not a regular file".into()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(ioerr(e)),
        _ => {}
    }
    options.create_new(exclusive);
    // A trusted external actor may race path changes; nonblocking open
    // prevents a swapped Unix FIFO from indefinitely pinning a worker.
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(synchronous.open_flags(no_follow));
    }
    let file = dir.open_with(path, options).map_err(ioerr)?;
    let metadata = file.metadata().map_err(ioerr)?;
    if metadata.is_dir() {
        return Err("EISDIR: illegal operation on a directory".into());
    }
    if !metadata.is_file() {
        return Err("ENOTSUP: not a regular file".into());
    }
    Ok(file)
}
pub(super) fn bounded(mut f: impl Read) -> TaskResult {
    let mut bytes = Vec::new();
    f.by_ref()
        .take((MAX_BINARY + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(ioerr)?;
    if bytes.len() > MAX_BINARY {
        return Err("EFBIG: per-operation file budget".into());
    }
    body(bytes)
}
#[cfg(unix)]
fn creation_mode(value: &Value, default: u32) -> Result<u32, &'static str> {
    if value.is_null() {
        return Ok(default);
    }
    value.as_u64().filter(|mode| *mode <= 0o777).map(|mode|mode as u32).ok_or("EINVAL: file mode")
}

#[cfg(unix)]
pub(super) fn edit_metadata(file: &cap_std::fs::File, op: &str, args: &Value) -> TaskResult {
    use cap_std::fs::{MetadataExt, PermissionsExt};
    use std::time::Duration;
    let meta = file.metadata().map_err(ioerr)?;
    if meta.is_file() && meta.nlink() != 1 {
        return Err("EACCES: linked file".into());
    }
    match op {
        #[cfg(target_os = "linux")]
        "fs.fd.chown" => return links::fchown(file, args),
        "fs.chmod" | "fs.fd.chmod" => {
            let mode = args[1].as_u64().filter(|m| *m <= 0o777).ok_or("EINVAL: invalid mode")?;
            // Never expand group or other access to application data.
            file.set_permissions(cap_std::fs::Permissions::from_mode(mode as u32 & 0o700))
                .map_err(ioerr)?;
        }
        "fs.utimes" | "fs.lutimes" | "fs.fd.utimes" => {
            let time = |value: &Value| {
                let seconds = value.as_f64().ok_or("EINVAL: invalid timestamp")?;
                let span = Duration::try_from_secs_f64(seconds.abs()).map_err(|_| "EINVAL: invalid timestamp")?;
                if seconds < 0.0 { UNIX_EPOCH.checked_sub(span) } else { UNIX_EPOCH.checked_add(span) }
                    .ok_or("EINVAL: timestamp out of range")
            };
            let times = std::fs::FileTimes::new()
                .set_accessed(time(&args[1])?)
                .set_modified(time(&args[2])?);
            file.try_clone().map_err(ioerr)?.into_std().set_times(times).map_err(ioerr)?;
        }
        _ => return Err("ENOTSUP: unsupported metadata operation".into()),
    }
    empty(Value::Null)
}

// Decimal strings preserve the full inode and timestamp precision across
// the JSON bridge. Directory listings and default stats keep numeric fields.
pub(super) fn stat_json(m: cap_std::fs::Metadata, bigint: bool) -> Value {
    if !bigint {
        return metadata_json(m);
    }
    let nanos = |time: std::io::Result<cap_std::time::SystemTime>| {
        time.map(|t| match t.into_std().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        })
        .unwrap_or(0)
    };
    #[cfg(unix)]
    let changed = {
        use cap_std::fs::MetadataExt;
        i128::from(m.ctime()) * 1_000_000_000 + i128::from(m.ctime_nsec())
    };
    #[cfg(not(unix))]
    let changed = nanos(m.modified());
    let times = [
        ("atime", nanos(m.accessed())),
        ("mtime", nanos(m.modified())),
        ("ctime", changed),
        ("birthtime", nanos(m.created())),
    ];
    let mut result = metadata_json(m);
    if let Some(fields) = result.as_object_mut() {
        for value in fields.values_mut() {
            if value.is_number() {
                *value = Value::String(value.to_string());
            }
        }
    }
    for (key, ns) in times {
        result[format!("{key}Ns")] = Value::String(ns.to_string());
        result[format!("{key}Ms")] = Value::String((ns / 1_000_000).to_string());
    }
    result
}

pub(super) fn metadata_json(m: cap_std::fs::Metadata) -> Value {
    let millis = |t: Result<cap_std::time::SystemTime, std::io::Error>| {
        t.ok()
            .map(|t| match t.into_std().duration_since(UNIX_EPOCH) {
                Ok(d) => d.as_secs_f64() * 1000.,
                Err(e) => -e.duration().as_secs_f64() * 1000.,
            })
            .unwrap_or(0.)
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut result = json!({"size":m.len(),"file":m.is_file(),"directory":m.is_dir(),"symlink":m.file_type().is_symlink(),"mtimeMs":millis(m.modified()),"atimeMs":millis(m.accessed()),"birthtimeMs":millis(m.created())});
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt;
        result["mode"] = json!(m.mode());
        result["uid"] = json!(m.uid());
        result["gid"] = json!(m.gid());
        result["ino"] = json!(m.ino());
        result["dev"] = json!(m.dev());
        result["nlink"] = json!(m.nlink());
        result["blksize"] = json!(m.blksize());
        result["blocks"] = json!(m.blocks());
        result["rdev"] = json!(m.rdev());
        result["ctimeMs"] = json!(m.ctime() as f64 * 1000. + m.ctime_nsec() as f64 / 1e6);
    }
    result
}
// Poll snapshots need only identity, change indicators and entry type. Keep
// the Linux identity and timestamp exact when they cross the JSON boundary.
fn watch_metadata(m: cap_std::fs::Metadata) -> Value {
    #[cfg(target_os = "linux")]
    {
        use cap_std::fs::MetadataExt;
        let modified = i128::from(m.mtime()) * 1_000_000_000 + i128::from(m.mtime_nsec());
        json!({
            "dev": m.dev().to_string(), "ino": m.ino().to_string(), "size": m.len().to_string(),
            "mtimeNs": modified.to_string(), "mode": m.mode(), "file": m.is_file(),
            "directory": m.is_dir(), "symlink": m.file_type().is_symlink()
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        metadata_json(m)
    }
}

// A canonical path or watch entry can be used for a later lookup. Keep
// Linux names distinct even when their lossy UTF-8 spellings are identical.
fn virtual_name(name: &std::ffi::OsStr) -> Value {
    #[cfg(target_os = "linux")]
    let key = match name.to_str() {
        Some(text) => Value::String(text.to_owned()),
        None => {
            use base64::{engine::general_purpose::STANDARD, Engine};
            use std::os::unix::ffi::OsStrExt;
            json!({"unixBytes": STANDARD.encode(name.as_bytes())})
        }
    };
    #[cfg(not(target_os = "linux"))]
    let key = Value::String(name.to_string_lossy().replace('\\', "/"));
    key
}

fn watch_entry(name: &std::ffi::OsStr, metadata: Value) -> Value {
    Value::Array(vec![virtual_name(name), metadata])
}

/// Bounded native codec for common one-shot operations.
fn codec(op: &str, args: &Value, input: Vec<u8>) -> TaskResult {
    use flate2::{
        read::{
            DeflateDecoder, DeflateEncoder, GzEncoder, MultiGzDecoder, ZlibDecoder, ZlibEncoder,
        },
        Compression,
    };
    if let Some(method @ ("brotliCompress" | "brotliDecompress" | "zstdCompress" | "zstdDecompress")) =
        op.strip_prefix("zlib.")
    {
        return codec_stream::one_shot(method, args, &input);
    }
    let level = args[0].as_i64().unwrap_or(-1);
    if !(-1..=9).contains(&level) {
        return Err("ERR_OUT_OF_RANGE: compression level".into());
    }
    let max = args[1]
        .as_u64()
        .unwrap_or(MAX_BINARY as u64)
        .min(MAX_BINARY as u64) as usize;
    let compression = if level == -1 {
        Compression::default()
    } else {
        Compression::new(level as u32)
    };
    let gzip = input.starts_with(&[0x1f, 0x8b]);
    if args[2].as_u64().unwrap_or(0) != 0 {
        return Err("EINVAL: invalid dictionary".into());
    }
    let data = input.as_slice();
    let reader: Box<dyn Read> = match op {
        "zlib.gzip" => Box::new(GzEncoder::new(data, compression)),
        "zlib.gunzip" => Box::new(MultiGzDecoder::new(data)),
        "zlib.deflate" => Box::new(ZlibEncoder::new(data, compression)),
        "zlib.inflate" => Box::new(ZlibDecoder::new(data)),
        "zlib.deflateRaw" => Box::new(DeflateEncoder::new(data, compression)),
        "zlib.inflateRaw" => Box::new(DeflateDecoder::new(data)),
        "zlib.unzip" if gzip => Box::new(MultiGzDecoder::new(data)),
        "zlib.unzip" => Box::new(ZlibDecoder::new(data)),
        _ => return Err("ENOTSUP: codec".into()),
    };
    let mut out = Vec::new();
    reader
        .take((max + 1) as u64)
        .read_to_end(&mut out)
        .map_err(|_| "Z_DATA_ERROR: compression stream failed")?;
    if out.len() > max {
        return Err("ERR_BUFFER_TOO_LARGE: bounded codec output".into());
    }
    body(out)
}
struct Authority {
    stdout: Option<std::sync::Mutex<Arc<std::fs::File>>>,
    stderr: Option<std::sync::Mutex<Arc<std::fs::File>>>,
    root: Option<Dir>,
    files: FileTable,
    codecs: codec_stream::Streams,
    metrics: Arc<Metrics>,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    closed: AtomicBool,
}
impl Authority {
    fn allowed(&self, scope: &Scope) -> bool {
        !self.closed.load(Ordering::Acquire)
            && (scope.0 == CODEC
                || scope.0 == SQLITE
                || scope.0 == HISTOGRAM
                || scope.0 == TRANSCODE
                || scope.0 == CRYPTO
                || scope.0 == FILE_CLEANUP
                || self
                    .permissions
                    .evaluate(&self.ctx, &scope.0, scope.1.as_deref(), None, false)
                    .allowed)
    }
    fn run(
        &self,
        op: &str,
        args: &Value,
        input: Vec<u8>,
        scope: &Scope,
        key: Option<CryptoLease>,
    ) -> TaskResult {
        if !self.allowed(scope) {
            if op == "crypto.execute" {
                use zeroize::Zeroize;
                let mut input = input;
                input.zeroize();
            }
            return Err("EACCES: capability not granted".into());
        }
        let input_len = input.len();
        let result = if op.starts_with("fs.fd.") && args[0].as_u64() == Some(1) {
            // Only an explicitly redirected child receives stdout. Do not
            // expose the host descriptor table or allow reads, seeks or chmod.
            let guard = self.stdout.as_ref().ok_or("EBADF: stdout unavailable")?
                .lock().map_err(|_|"EIO: stdout lock")?;
            let mut out = guard.as_ref();
            match op {
                "fs.fd.write" if args[1].is_null() => {
                    if out.metadata().map_err(ioerr)?.len() + input_len as u64 > CHILD_OUTPUT_LIMIT {
                        return Err("EFBIG: child output limit".into());
                    }
                    empty(json!(out.write(&input).map_err(ioerr)?))
                }
                #[cfg(target_os = "linux")]
                "fs.fd.outputReady" => {
                    if out.metadata().map_err(ioerr)?.len() >= CHILD_OUTPUT_LIMIT {
                        return Err("EFBIG: child output limit".into());
                    }
                    wasi::output_ready(out)
                }
                "fs.fd.sync" => {
                    out.sync_all().map_err(ioerr)?;
                    empty(Value::Null)
                }
                _ => Err("EBADF: unsupported stdout operation".into()),
            }
        } else if op.starts_with("fs.fd.") && args[0].as_u64() == Some(2) {
            // Write only to the operator-supplied pipe or terminal, never a guest path.
            let guard = self.stderr.as_ref().ok_or("EBADF: stderr unavailable")?
                .lock().map_err(|_| "EIO: stderr lock")?;
            let mut err = guard.as_ref();
            match op {
                #[cfg(target_os = "linux")]
                "fs.fd.outputReady" => wasi::output_ready(err),
                "fs.fd.write" if args[1].is_null() => empty(json!(err.write(&input).map_err(ioerr)?)),
                _ => Err("EBADF: unsupported stderr operation".into()),
            }
        } else if op.starts_with("fs.fd.") {
            self.files.run(self.root.as_ref(), op, args, input)
        } else if op == "crypto.execute" {
            super::node_crypto::task(args, input, key)
        } else if op.starts_with("histogram.") {
            super::node_histogram::run(op, args, &input)
        } else if op == "buffer.transcode" {
            transcode::convert(args, &input)
        } else if let Some(method) = op.strip_prefix("zlib.stream.") {
            self.codecs.run(method, args, input)
        } else if op.starts_with("zlib.") {
            codec(op, args, input)
        } else if op == "dns.lookupService" {
            let ip = args[0].as_str().and_then(|s| s.parse().ok()).ok_or("EINVAL: IP address")?;
            let port = args[1].as_u64().and_then(|v| u16::try_from(v).ok()).ok_or("EINVAL: port")?;
            let addr = std::net::SocketAddr::new(ip, port);
            let (hostname, service) = dns_lookup::getnameinfo(&addr, 0)
                .map_err(|_| "ENOTFOUND: DNS reverse lookup failed")?;
            empty(json!({ "hostname": hostname, "service": service }))
        } else if op == "dns.lookup" {
            let host = args[0].as_str().ok_or("EINVAL: hostname")?;
            let family = args[1].as_u64().unwrap_or(0);
            if !matches!(family, 0 | 4 | 6) {
                return Err("EINVAL: DNS family".into());
            }
            use dns_lookup::{AddrFamily, AddrInfoHints, SockType};
            let requested = args[2].as_u64().unwrap_or(0);
            if requested & !56 != 0 {
                return Err("EINVAL: DNS hints".into());
            }
            #[cfg(unix)]
            let flags = (if requested & 8 != 0 { libc::AI_V4MAPPED } else { 0 })
                | (if requested & 16 != 0 { libc::AI_ALL } else { 0 })
                | (if requested & 32 != 0 { libc::AI_ADDRCONFIG } else { 0 });
            #[cfg(not(unix))]
            let flags = if requested != 0 { return Err("ENOTSUP: DNS hints".into()) } else { 0 };
            let hints = AddrInfoHints {
                address: match family {
                    4 => AddrFamily::Inet.into(),
                    6 => AddrFamily::Inet6.into(),
                    _ => 0,
                },
                flags,
                socktype: SockType::Stream.into(),
                ..Default::default()
            };
            let mut addresses = Vec::new();
            let results = dns_lookup::getaddrinfo(Some(host), None, Some(hints))
                .map_err(|_| "ENOTFOUND: DNS lookup failed")?;
            for result in results {
                let ip = result.map_err(|_| "ENOTFOUND: invalid DNS result")?.sockaddr.ip();
                let f = if ip.is_ipv4() { 4 } else { 6 };
                if family != 0 && family != f {
                    continue;
                }
                let v = json!({"address":ip.to_string(),"family":f});
                if !addresses.contains(&v) {
                    addresses.push(v);
                }
            }
            if addresses.is_empty() {
                Err("ENOTFOUND: no matching address".into())
            } else {
                empty(json!(addresses))
            }
        } else {
            let dir = self
                .root
                .as_ref()
                .ok_or("EACCES: app storage unavailable")?;
            #[cfg(target_os = "linux")]
            let bound = op
                .strip_prefix("fs.wasi.")
                .map(|name| wasi::bind(dir, name, args))
                .transpose()?;
            #[cfg(target_os = "linux")]
            let (dir, target_dir, op, args) = match &bound {
                Some(b) => (&b.dir, b.destination.as_ref().unwrap_or(&b.dir), b.op, &b.request),
                None => (dir, dir, op, args),
            };
            #[cfg(not(target_os = "linux"))]
            let target_dir = dir;
            if cfg!(target_os = "linux")
                && op == "fs.rm"
                && args[2].as_bool() == Some(true)
                && args[0].as_str() == Some("")
            {
                return empty(Value::Null);
            }
            let (p, suffix) = file_path(&args[0])?;
            match op {
                "fs.read" | "fs.write" | "fs.truncate" if suffix != PathSuffix::None => {
                    Err(suffix.regular_error(dir, &p, op == "fs.write"))
                }
                #[cfg(target_os = "linux")]
                "fs.wasi.open" => {
                    wasi::open(&self.files, dir, &p, suffix != PathSuffix::None, args)
                }
                #[cfg(target_os = "linux")]
                "fs.wasi.advise" => FileTable::advise(&dir.open(".").map_err(ioerr)?, args),
                #[cfg(target_os = "linux")]
                "fs.wasi.subdirTimes" => {
                    let entry = dir.open(".").map_err(ioerr)?;
                    let request = wasi::times(args, &entry.metadata().map_err(ioerr)?)?;
                    edit_metadata(&entry, "fs.fd.utimes", &request)
                }
                #[cfg(target_os = "linux")]
                "fs.wasi.sync" => {
                    // Reopen "." on the verified directory. A capability
                    // handle may itself be O_PATH and unsuitable for fsync.
                    dir.open(".").map_err(ioerr)?.sync_all().map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.read" => {
                    let mut options = OpenOptions::new();
                    options.read(true);
                    bounded(open_regular(dir, &p, &mut options)?)
                }
                "fs.write" => {
                    let mut options = OpenOptions::new();
                    options.write(true).create(true);
                    #[cfg(unix)]
                    {
                        use cap_std::fs::OpenOptionsExt;
                        options.mode(creation_mode(&args[2], 0o666)?);
                    }
                    let flag = args[1].as_str().ok_or("EINVAL: file open flags")?;
                    match flag {
                        "a" | "ax" => {
                            options.append(true);
                        }
                        "w" | "wx" => {
                            options.truncate(true);
                        }
                        _ => return Err("ENOTSUP: file open flags".into()),
                    }
                    let exclusive = matches!(flag, "wx" | "ax");
                    // An exclusive append can only succeed on a new, empty file.
                    if flag == "a"
                        && dir
                            .metadata(&p)
                            .map(|m| m.len())
                            .unwrap_or(0)
                            .saturating_add(input.len() as u64)
                            > MAX_BINARY as u64
                    {
                        return Err("EFBIG: append budget".into());
                    }
                    open_regular_mode(dir, &p, &mut options, SyncMode::None, false, exclusive)?
                        .write_all(&input)
                        .map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.stat" | "fs.lstat" => {
                    let m = if op == "fs.lstat" && suffix == PathSuffix::None {
                        dir.symlink_metadata(&p)
                    } else {
                        dir.metadata(&p)
                    }
                    .map_err(ioerr)?;
                    suffix.check_type(&m)?;
                    empty(stat_json(m, args[1].as_bool() == Some(true)))
                }
                "fs.link" | "fs.readlink" | "fs.copyLink" if suffix != PathSuffix::None => {
                    if !dir.metadata(&p).map_err(ioerr)?.is_dir() {
                        return Err("ENOTDIR: directory required".into());
                    }
                    if op == "fs.link" {
                        Err("EPERM: directory hard link".into())
                    } else {
                        Err("EINVAL: expected a symbolic link".into())
                    }
                }
                "fs.link" => links::hard_link(dir, &p, target_dir, args),
                "fs.symlink" => {
                    suffix.check_link_name(dir, &p)?;
                    links::symlink(dir, &p, args)
                }
                "fs.readlink" => links::readlink(dir, &p),
                #[cfg(target_os = "linux")]
                "fs.copyReplace" => {
                    if suffix != PathSuffix::None {
                        return Err(suffix.regular_error(dir, &p, false));
                    }
                    let count = copy_file::replace(dir, &p, args, || self.allowed(scope))?;
                    self.metrics.file_read_bytes.fetch_add(count, Ordering::Relaxed);
                    self.metrics.file_written_bytes.fetch_add(count, Ordering::Relaxed);
                    empty(Value::Null)
                }
                #[cfg(target_os = "linux")]
                "fs.copyLink" => links::copy_link(dir, &p, args, || self.allowed(scope)),
                #[cfg(target_os = "linux")]
                "fs.chown" | "fs.lchown" => links::chown(dir, &p, suffix, op == "fs.chown", args),
                "fs.realpath" => {
                    if suffix != PathSuffix::None {
                        suffix.check_type(&dir.metadata(&p).map_err(ioerr)?)?;
                    }
                    // cap-std returns a path relative to the directory capability.
                    let canonical = dir.canonicalize(&p).map_err(ioerr)?;
                    let mut result = std::ffi::OsString::from("/");
                    for component in canonical.components() {
                        if let Component::Normal(part) = component {
                            if result.len() > 1 {
                                result.push("/");
                            }
                            result.push(part);
                        }
                    }
                    empty(virtual_name(&result))
                }
                "fs.truncate" => {
                    let length = args[1].as_u64().ok_or("EINVAL: invalid file length")?;
                    if length > MAX_BINARY as u64 {
                        return Err("EFBIG: truncate budget".into());
                    }
                    open_regular(dir, &p, OpenOptions::new().write(true))?
                        .set_len(length)
                        .map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.rm" => {
                    if p == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    let force = args[2].as_bool() == Some(true);
                    // Never traverse a symbolic link supplied as the target.
                    let removal = match dir.symlink_metadata(&p) {
                        Ok(m) => {
                            suffix.check_entry(&m)?;
                            #[cfg(target_os = "linux")]
                            verify_removal(&m, &args[3])?;
                            if !m.is_dir() {
                                dir.remove_file(&p)
                            } else if args[1].as_bool() == Some(true) {
                                dir.remove_dir_all(&p)
                            } else {
                                return Err("ERR_FS_EISDIR: directory requires recursive".into());
                            }
                        }
                        Err(error) => Err(error),
                    };
                    if let Err(error) = removal {
                        if !force || error.kind() != std::io::ErrorKind::NotFound {
                            return Err(removal_error(error));
                        }
                    }
                    empty(Value::Null)
                }
                #[cfg(target_os = "linux")]
                "fs.statfs" => {
                    use cap_std::fs::OpenOptionsExt;
                    let mut options = OpenOptions::new();
                    let flags = if suffix != PathSuffix::None { libc::O_DIRECTORY } else { 0 };
                    options.read(true).custom_flags(libc::O_NONBLOCK | flags);
                    let entry = dir.open_with(&p, &options).map_err(ioerr)?;
                    let stats = rustix::fs::fstatfs(&entry).map_err(|err| ioerr(err.into()))?;
                    // Keep counters exact until the caller selects bigint or number.
                    empty(json!({
                        "type": stats.f_type.to_string(), "bsize": stats.f_bsize.to_string(),
                        "frsize": stats.f_frsize.to_string(), "blocks": stats.f_blocks.to_string(),
                        "bfree": stats.f_bfree.to_string(), "bavail": stats.f_bavail.to_string(),
                        "files": stats.f_files.to_string(), "ffree": stats.f_ffree.to_string(),
                    }))
                }
                #[cfg(unix)]
                "fs.chmod" | "fs.utimes" | "fs.lutimes" => {
                    use cap_std::fs::OpenOptionsExt;
                    use cap_std::fs::MetadataExt;
                    let meta = dir.symlink_metadata(&p).map_err(ioerr)?;
                    suffix.check_type(&meta)?;
                    #[cfg(target_os = "linux")]
                    let times = bound.as_ref().map(|_| wasi::times(args, &meta)).transpose()?;
                    #[cfg(target_os = "linux")]
                    let args = times.as_ref().unwrap_or(args);
                    #[cfg(target_os = "linux")]
                    if op == "fs.lutimes" && meta.file_type().is_symlink() {
                        return links::lutimes(dir, &p, args, &meta);
                    }
                    if p == Path::new(".") || !(meta.is_dir() || meta.is_file()) {
                        return Err("ENOTSUP: private file or subdirectory required".into());
                    }
                    let mut options = OpenOptions::new();
                    let flags = if meta.is_dir() { libc::O_DIRECTORY } else { 0 };
                    options.read(true).custom_flags(flags | libc::O_NOFOLLOW | libc::O_NONBLOCK);
                    let entry = dir.open_with(&p, &options).map_err(ioerr)?;
                    let actual = entry.metadata().map_err(ioerr)?;
                    if actual.dev() != meta.dev() || actual.ino() != meta.ino()
                        || (actual.is_file() && actual.nlink() != 1) {
                        return Err("EACCES: linked or replaced file".into());
                    }
                    edit_metadata(&entry, op, args)
                }
                "fs.mkdir" => {
                    let mut builder = cap_std::fs::DirBuilder::new();
                    #[cfg(unix)]
                    {
                        use cap_std::fs::DirBuilderExt;
                        builder.mode(creation_mode(&args[2], 0o777)?);
                    }
                    if args[1].as_bool() != Some(true) {
                        if suffix == PathSuffix::Dot {
                            suffix.check_type(&dir.metadata(&p).map_err(ioerr)?)?;
                            return Err("EEXIST: directory exists".into());
                        }
                        dir.create_dir_with(&p, &builder).map_err(ioerr)?;
                        // Only disposable temporary directories request an identity.
                        // Keep it exact for the existing no-follow rm check.
                        #[cfg(target_os = "linux")]
                        let created = if args[3].as_bool() == Some(true) {
                            use cap_std::fs::MetadataExt;
                            let meta = dir.symlink_metadata(&p).map_err(ioerr)?;
                            if !meta.is_dir() {
                                return Err("EACCES: temporary directory changed".into());
                            }
                            json!([meta.dev().to_string(), meta.ino().to_string()])
                        } else {
                            Value::Null
                        };
                        #[cfg(not(target_os = "linux"))]
                        let created = Value::Null;
                        empty(created)
                    } else {
                        let mut first = Value::Null;
                        let mut current = PathBuf::new();
                        for component in p.components() {
                            current.push(component);
                            match dir.create_dir_with(&current, &builder) {
                                Ok(()) if first.is_null() => {
                                    let prefix =
                                        if args[0].as_str().is_some_and(|s| s.starts_with('/')) {
                                            "/"
                                        } else {
                                            ""
                                        };
                                    first = json!(format!(
                                        "{prefix}{}",
                                        current.to_string_lossy().replace('\\', "/")
                                    ));
                                }
                                Ok(()) => {}
                                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                                    if !dir.metadata(&current).map_err(ioerr)?.is_dir() {
                                        return Err(if current == p && suffix != PathSuffix::Dot {
                                            "EEXIST: path exists"
                                        } else {
                                            "ENOTDIR: non-directory parent"
                                        }
                                        .into());
                                    }
                                }
                                Err(e) => return Err(ioerr(e)),
                            }
                        }
                        empty(first)
                    }
                }
                "fs.readdir" | "fs.watchSnapshot" => {
                    let snapshot = op == "fs.watchSnapshot";
                    let mut entries = Vec::new();
                    let mut parents = vec![PathBuf::new()];
                    if snapshot {
                        let root = dir.metadata(&p).map_err(ioerr)?;
                        if !root.is_dir() {
                            let name = p.file_name().ok_or("EINVAL: watch path")?;
                            entries.push(watch_entry(name, watch_metadata(root)));
                            parents.clear();
                        }
                    }
                    let mut bytes = 0;
                    while let Some(parent) = parents.pop() {
                        if !self.allowed(scope) {
                            return Err("EACCES: capability revoked".into());
                        }
                        let prefix = parent.to_string_lossy().replace('\\', "/");
                        let listing = match dir.read_dir(p.join(&parent)) {
                            Ok(listing) => listing,
                            Err(e)
                                if snapshot
                                    && e.kind() == std::io::ErrorKind::NotFound
                                    && !parent.as_os_str().is_empty() =>
                            {
                                continue
                            }
                            Err(e) => return Err(ioerr(e)),
                        };
                        for e in listing {
                            let e = match e {
                                Ok(e) => e,
                                Err(e)
                                    if snapshot
                                        && e.kind() == std::io::ErrorKind::NotFound =>
                                {
                                    continue
                                }
                                Err(e) => return Err(ioerr(e)),
                            };
                            let name = e.file_name();
                            // An in-flight cp replacement is private to the
                            // producer, even to a concurrent watch or glob.
                            #[cfg(target_os = "linux")]
                            if copy_file::is_stage_name(&name) {
                                continue;
                            }
                            let t = match e.file_type() {
                                Ok(t) => t,
                                Err(e)
                                    if snapshot
                                        && e.kind() == std::io::ErrorKind::NotFound =>
                                {
                                    continue
                                }
                                Err(e) => return Err(ioerr(e)),
                            };
                            bytes += name.len() + prefix.len();
                            if entries.len() >= 16384 || bytes > MAX_BINARY {
                                return Err("EFBIG: directory entry budget".into());
                            }
                            if args[1].as_bool() == Some(true) && t.is_dir() {
                                parents.push(parent.join(&name));
                            }
                            if snapshot {
                                if entries.len() >= 2048 || bytes > 1024 * 1024 {
                                    return Err("EFBIG: watch snapshot budget".into());
                                }
                                let relative = parent.join(&name);
                                let meta = match dir.symlink_metadata(p.join(&relative)) {
                                    Ok(meta) => meta,
                                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                                    Err(e) => return Err(ioerr(e)),
                                };
                                let mut value = watch_metadata(meta);
                                if args[1].as_bool() == Some(true) && t.is_symlink() {
                                    let target = match dir.metadata(p.join(&relative)) {
                                        Ok(target) => watch_metadata(target),
                                        Err(_) => Value::Null,
                                    };
                                    value["target"] = target;
                                }
                                entries.push(watch_entry(relative.as_os_str(), value));
                            } else {
                                #[cfg(unix)]
                                let socket = cap_std::fs::FileTypeExt::is_socket(&t);
                                #[cfg(not(unix))]
                                let socket = false;
                                let mut entry = json!({"name":name.to_string_lossy(),"prefix":prefix,
                                    "file":t.is_file(),"directory":t.is_dir(),"symlink":t.is_symlink(),"socket":socket});
                                #[cfg(unix)]
                                {
                                    use base64::{engine::general_purpose::STANDARD, Engine};
                                    use std::os::unix::ffi::OsStrExt;
                                    if name.to_str().is_none() {
                                        entry["nameBytes"] = json!(STANDARD.encode(name.as_bytes()));
                                    }
                                    if parent.to_str().is_none() {
                                        entry["prefixBytes"] = json!(STANDARD.encode(parent.as_os_str().as_bytes()));
                                    }
                                }
                                entries.push(entry);
                            }
                        }
                    }
                    empty(json!(entries))
                }
                "fs.unlink" => {
                    if p == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    if suffix != PathSuffix::None {
                        suffix.check_entry(&dir.symlink_metadata(&p).map_err(ioerr)?)?;
                        return Err("EISDIR: cannot unlink a directory".into());
                    }
                    dir.remove_file(&p).map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.rmdir" => {
                    if p == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    // Recursive rmdir accepts directory targets only. Keep
                    // files and symlinks out of the generic rm path.
                    let recursive = args[1].as_bool() == Some(true);
                    if recursive || suffix != PathSuffix::None {
                        let meta = dir.symlink_metadata(&p).map_err(ioerr)?;
                        suffix.check_entry(&meta)?;
                        #[cfg(target_os = "linux")]
                        verify_removal(&meta, &args[3])?;
                        if !meta.is_dir() {
                            return Err("ENOTDIR: not a directory".into());
                        }
                    }
                    if recursive {
                        dir.remove_dir_all(&p).map_err(removal_error)?;
                    } else {
                        dir.remove_dir(&p).map_err(removal_error)?;
                    }
                    empty(Value::Null)
                }
                "fs.rename" => {
                    let (to, target_suffix) = file_path(&args[1])?;
                    if p == Path::new(".") || to == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    if suffix != PathSuffix::None || target_suffix != PathSuffix::None {
                        let source = dir.symlink_metadata(&p).map_err(ioerr)?;
                        suffix.check_entry(&source)?;
                        // A trailing slash on a new name permits moving an
                        // existing directory, never a file or a link.
                        target_suffix.check_entry(&source)?;
                    }
                    dir.rename(&p, target_dir, &to).map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.access" => {
                    use cap_primitives::fs::{access, AccessModes, AccessType, FollowSymlinks};
                    let mode = args[1].as_u64().unwrap_or(0);
                    if mode > 7 {
                        return Err("EINVAL: access mode".into());
                    }
                    if suffix != PathSuffix::None {
                        suffix.check_type(&dir.metadata(&p).map_err(ioerr)?)?;
                    }
                    let check = if mode == 0 {
                        AccessType::Exists
                    } else {
                        AccessType::Access(AccessModes {
                            readable: mode & 4 != 0,
                            writable: mode & 2 != 0,
                            executable: mode & 1 != 0,
                        })
                    };
                    let root = dir.try_clone().map_err(ioerr)?.into_std_file();
                    access(&root, &p, check, FollowSymlinks::Yes).map_err(ioerr)?;
                    empty(Value::Null)
                }
                _ => Err("ENOTSUP: filesystem operation".into()),
            }
        };
        if let Ok(ref data) = result {
            if matches!(op, "fs.read" | "fs.fd.read" | "fs.fd.readFile") {
                self.metrics.file_read_bytes.fetch_add(
                    data.bytes.as_ref().map(Vec::len).unwrap_or(0) as u64,
                    Ordering::Relaxed,
                );
            }
            if matches!(op, "fs.write" | "fs.fd.writeFile") {
                self.metrics
                    .file_written_bytes
                    .fetch_add(input_len as u64, Ordering::Relaxed);
            }
            if op == "fs.fd.write" {
                self.metrics
                    .file_written_bytes
                    .fetch_add(data.value.as_u64().unwrap_or(0), Ordering::Relaxed);
            }
        }
        if !self.allowed(scope) {
            return Err("EACCES: capability revoked".into());
        }
        result
    }
}
struct Pending {
    id: u64,
    scope: Scope,
    result: TaskResult,
    crypto_reservation: usize,
}
pub struct NodeTasks {
    databases: sqlite::Databases,
    authority: Arc<Authority>,
    runtime: Handle,
    wake: Arc<Wake>,
    metrics: Arc<Metrics>,
    tx: mpsc::Sender<Pending>,
    rx: mpsc::Receiver<Pending>,
    pending: usize,
    crypto_pending: usize,
    crypto_reserved: usize,
    crypto_data_count: usize,
    crypto_data_bytes: usize,
    crypto_workers: Arc<tokio::sync::Semaphore>,
    data: HashMap<u64, (Scope, Vec<u8>)>,
}
// Resolve both components from directory handles. A redirected child must
// never become the ambient root of the application's filesystem authority.
fn open_node_files(sandbox: &Path) -> Result<Dir, String> {
    std::fs::create_dir_all(sandbox).map_err(ioerr)?;
    let mut dir = Dir::open_ambient_dir(sandbox, ambient_authority()).map_err(ioerr)?;
    for name in ["storage", "node-files"] {
        match dir.create_dir(name) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(ioerr(error)),
            _ => {}
        }
        let child = cap_primitives::fs::open_dir_nofollow(&dir.into_std_file(), Path::new(name))
            .map_err(ioerr)?;
        dir = Dir::from_std_file(child);
    }
    Ok(dir)
}

#[cfg(all(test, unix))]
#[test]
fn node_files_reject_redirected_storage_and_private_directory() {
    for prefix in ["storage", "storage/node-files"] {
        let sandbox = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let link = sandbox.path().join(prefix);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(other.path(), link).unwrap();
        assert!(open_node_files(sandbox.path()).is_err());
        assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
    }
}

impl NodeTasks {
    #[cfg(target_os = "linux")]
    pub(super) fn socket_parent(&self, path: &str) -> Result<Dir, String> {
        if !self.authority.allowed(&(FS_CAPABILITY.into(), None)) {
            return Err("EACCES: app files revoked".into());
        }
        let dir = self.authority.root.as_ref().ok_or("EACCES: no app files")?;
        let relative = virtual_path(path)?;
        let parent = relative.parent().ok_or("EINVAL: socket parent")?;
        if parent.as_os_str().is_empty() {
            dir.try_clone().map_err(ioerr)
        } else {
            dir.open_dir(parent).map_err(ioerr)
        }
    }

    pub fn new(
        root: Option<&Path>,
        stdout: Option<Arc<std::fs::File>>,
        stderr: Option<Arc<std::fs::File>>,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        runtime: Handle,
        wake: Arc<Wake>,
        metrics: Arc<Metrics>,
    ) -> Result<Self, String> {
        let root = root.map(open_node_files).transpose()?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            databases: sqlite::Databases::default(),
            authority: Arc::new(Authority {
                stdout: stdout.map(std::sync::Mutex::new),
                stderr: stderr.map(std::sync::Mutex::new),
                root,
                codecs: codec_stream::Streams::default(),
                files: FileTable::new(
                    permissions.clone(),
                    ctx.generation_id.clone(),
                    runtime.clone(),
                    metrics.clone(),
                ),
                metrics: metrics.clone(),
                permissions,
                ctx,
                closed: AtomicBool::new(false),
            }),
            runtime,
            wake,
            metrics,
            tx,
            rx,
            pending: 0,
            crypto_pending: 0,
            crypto_reserved: 0,
            crypto_data_count: 0,
            crypto_data_bytes: 0,
            crypto_workers: Arc::new(tokio::sync::Semaphore::new(8)),
            data: HashMap::new(),
        })
    }
    fn scope(op: &str, args: &Value) -> Result<Scope, String> {
        if matches!(op, "dns.lookup" | "dns.lookupService") {
            let host = args[0]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 253 && !s.contains('\0'))
                .ok_or("EINVAL: DNS host")?;
            Ok((DNS_CAPABILITY.into(), Some(host.to_string())))
        } else if op == "crypto.execute" {
            Ok((CRYPTO.into(), None))
        } else if matches!(op, "histogram.import" | "histogram.export" | "histogram.stats" | "histogram.qrde" | "histogram.ranks") {
            Ok((HISTOGRAM.into(), None))
        } else if op == "buffer.transcode" {
            Ok((TRANSCODE.into(), None))
        } else if op.starts_with("zlib.") {
            Ok((CODEC.into(), None))
        } else if op == "fs.fd.close" {
            Ok((FILE_CLEANUP.into(), None))
        } else if op.starts_with("fs.") {
            Ok((FS_CAPABILITY.into(), None))
        } else {
            Err("ENOTSUP: task operation".into())
        }
    }
    fn deliver(&mut self, id: u64, scope: Scope, result: TaskResult) -> Result<Value, String> {
        if !self.authority.allowed(&scope) {
            return Err("EACCES: capability revoked".into());
        }
        let ResultData {
            value,
            bytes,
            generated,
        } = result?;
        if generated.is_some() {
            return Err("EIO: undelivered generated key".into());
        }
        let len = bytes.as_ref().map(Vec::len);
        if let Some(bytes) = bytes {
            let crypto = scope.0 == CRYPTO;
            let count = if crypto {
                self.crypto_data_count
            } else {
                self.data.len() - self.crypto_data_count
            };
            if count >= if crypto { MAX_CRYPTO_TASKS } else { MAX_TASKS } {
                return Err("ENOBUFS: unread task results".into());
            }
            if crypto {
                if self.crypto_reserved + self.crypto_data_bytes + bytes.capacity()
                    > MAX_CRYPTO_BYTES
                {
                    return Err("ENOBUFS: crypto result budget".into());
                }
                self.crypto_data_count += 1;
                self.crypto_data_bytes += bytes.capacity();
            }
            self.data.insert(id, (scope, bytes));
        }
        Ok(json!({"value":value,"bytes":len}))
    }
    pub fn submit(
        &mut self,
        id: u64,
        op: String,
        args: Value,
        input: Vec<u8>,
        async_job: bool,
    ) -> Result<Value, String> {
        if op.starts_with("sqlite.") {
            if async_job || self.authority.closed.load(Ordering::Acquire) {
                return Err("ERR_INVALID_STATE: synchronous database unavailable".into());
            }
            let result = self.databases.call(op, args, input);
            return self.deliver(id, (SQLITE.into(), None), result);
        }
        self.submit_inner(id, op, args, input, async_job, None)
    }
    pub(super) fn submit_crypto(
        &mut self,
        id: u64,
        args: Value,
        input: Vec<u8>,
        key: Option<CryptoLease>,
    ) -> Result<Value, String> {
        self.submit_inner(id, "crypto.execute".into(), args, input, true, key)
    }
    fn submit_inner(
        &mut self,
        id: u64,
        op: String,
        args: Value,
        input: Vec<u8>,
        async_job: bool,
        key: Option<CryptoLease>,
    ) -> Result<Value, String> {
        let mut input = zeroize::Zeroizing::new(input);
        if op.starts_with("fs.") {
            self.metrics
                .file_input_copied
                .fetch_add(input.len() as u64, Ordering::Relaxed);
        }
        if input.len() > MAX_BINARY {
            return Err("EFBIG: task input budget".into());
        }
        let scope = Self::scope(&op, &args)?;
        if !self.authority.allowed(&scope) {
            return Err("EACCES: capability not granted".into());
        }
        if !async_job {
            let result = self
                .authority
                .run(&op, &args, std::mem::take(&mut *input), &scope, None);
            return self.deliver(id, scope, result);
        }
        let crypto = scope.0 == CRYPTO;
        let data_count = if crypto {
            self.crypto_data_count
        } else {
            self.data.len() - self.crypto_data_count
        };
        let limit = if crypto {
            MAX_CRYPTO_TASKS
        } else if scope.0 == FILE_CLEANUP {
            MAX_TASKS + 128
        } else if matches!(op.as_str(), "fs.access" | "fs.fd.open" | "fs.symlink" | "fs.link" | "fs.lchown" | "fs.chown")
            && input.is_empty() && args[1].as_str().is_none_or(|v| v.len() <= 4096)
            && args[0].as_str().is_some_and(|p| p.len() <= 4096) {
            // These path and metadata jobs carry no binary payload or returned buffers. Keep a
            // separate ceiling for bursts while reserving room for closes.
            MAX_TASKS + 32
        } else {
            MAX_TASKS
        };
        let pending = if crypto {
            self.crypto_pending
        } else {
            self.pending
        };
        if pending + data_count >= limit {
            return Err("ENOBUFS: native task budget".into());
        }
        let mut reservation = 0;
        if crypto {
            // Reserve both input and an upper bound for output until delivery;
            // permit 1000+ small authentication jobs without unbounded memory.
            let output = if args[0] == "random" {
                args[1][0].as_u64().unwrap_or(0).min(MAX_BINARY as u64) as usize
            } else if args[0] == "prime.generate" {
                args[1][0].as_u64().unwrap_or(0).div_ceil(8).min(MAX_BINARY as u64) as usize
            } else if args[0] == "asym.generate" {
                4096
            } else if args[0].as_str().is_some_and(super::node_crypto::is_argon2) {
                args[1][1].as_u64().unwrap_or(0).min(MAX_BINARY as u64) as usize
            } else if args[0] == "hkdf" {
                args[1][1].as_u64().unwrap_or(0).min(64 * 255) as usize
            } else if args[0].as_str().is_some_and(super::node_crypto::is_cipher) {
                // Cipher jobs reuse the admitted Vec, whose capacity includes
                // padding/tag room. No second payload allocation is reserved.
                0
            } else {
                512
            };
            reservation = input.capacity() + output + key.as_ref().map_or(0, |k| k.weight());
            let delivered = self.crypto_data_bytes;
            if self.crypto_reserved + reservation + delivered > MAX_CRYPTO_BYTES {
                return Err("ENOBUFS: crypto byte budget".into());
            }
            self.crypto_reserved += reservation;
            self.crypto_pending += 1;
        } else {
            self.pending += 1;
        }
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let authority = self.authority.clone();
        let metrics = self.metrics.clone();
        metrics.active_tasks.fetch_add(1, Ordering::Relaxed);
        if crypto {
            let workers = self.crypto_workers.clone();
            self.runtime.spawn(async move {
                let result = match workers.acquire_owned().await {
                    Ok(permit) => {
                        let scope2 = scope.clone();
                        tokio::task::spawn_blocking(move || {
                            let _permit = permit;
                            authority.run(&op, &args, std::mem::take(&mut *input), &scope2, key)
                        })
                        .await
                        .unwrap_or_else(|_| Err("EIO: crypto worker failed".into()))
                    }
                    Err(_) => Err("EACCES: crypto generation closed".into()),
                };
                metrics.active_tasks.fetch_sub(1, Ordering::Relaxed);
                if tx
                    .send(Pending {
                        id,
                        scope,
                        result,
                        crypto_reservation: reservation,
                    })
                    .is_ok()
                {
                    wake.notify()
                }
            });
        } else {
            self.runtime.spawn_blocking(move || {
                let result = authority.run(&op, &args, std::mem::take(&mut *input), &scope, None);
                metrics.active_tasks.fetch_sub(1, Ordering::Relaxed);
                if tx
                    .send(Pending {
                        id,
                        scope,
                        result,
                        crypto_reservation: 0,
                    })
                    .is_ok()
                {
                    wake.notify()
                }
            });
        }
        Ok(Value::Null)
    }
    pub fn poll(&mut self, out: &mut Vec<Value>, crypto: &mut super::node_crypto::CryptoTable) {
        while let Ok(Pending {
            id,
            scope,
            result,
            crypto_reservation,
        }) = self.rx.try_recv()
        {
            if scope.0 == CRYPTO {
                self.crypto_pending -= 1;
                self.crypto_reserved -= crypto_reservation;
            } else {
                self.pending -= 1;
            }
            let result = result.and_then(|mut r| {
                if !self.authority.allowed(&scope) {
                    return Err("EACCES: capability revoked".into());
                }
                if let Some((spec, der)) = r.generated.take() {
                    crypto.generated_pair(&spec, &der)
                } else if scope.0 == CRYPTO && !r.value["derived_key"].is_null() {
                    let bytes = r.bytes.take().ok_or("EIO: missing derived key")?;
                    crypto.key_insert(&r.value["derived_key"], bytes)
                } else {
                    Ok(r)
                }
            });
            let result = match self.deliver(id, scope, result) {
                Ok(v) => json!({"ok":v}),
                Err(e) => json!({"error":e}),
            };
            out.push(json!(["task", id, result]));
        }
    }
    pub fn take(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        let (scope, buf) = self.data.remove(&id)?;
        if scope.0 == CRYPTO {
            self.crypto_data_count -= 1;
            self.crypto_data_bytes -= buf.capacity();
        }
        (buf.len() == n && self.authority.allowed(&scope)).then_some(buf)
    }
}
impl Drop for NodeTasks {
    fn drop(&mut self) {
        self.authority.closed.store(true, Ordering::Release);
        self.crypto_workers.close();
        self.authority.files.shutdown();
        self.authority.codecs.shutdown();
    }
}
