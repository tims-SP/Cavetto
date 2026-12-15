//! Bounded native filesystem/DNS jobs. The Node layer never receives a real
//! host path or a raw directory descriptor. Admission and result delivery use
//! the same generation Permission Engine as TCP.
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
    net::ToSocketAddrs,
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
const MAX_CRYPTO_TASKS: usize = 4096;
const MAX_CRYPTO_BYTES: usize = 32 * 1024 * 1024;
const CRYPTO: &str = "compute.crypto";
const CODEC: &str = "compute.zlib";
const FILE_CLEANUP: &str = "storage.app.files.cleanup";
type Scope = (String, Option<String>);
pub(super) fn ioerr(e: std::io::Error) -> String {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => "ENOENT",
        std::io::ErrorKind::PermissionDenied => "EACCES",
        std::io::ErrorKind::AlreadyExists => "EEXIST",
        std::io::ErrorKind::InvalidInput => "EINVAL",
        std::io::ErrorKind::IsADirectory => "EISDIR",
        std::io::ErrorKind::NotADirectory => "ENOTDIR",
        _ => "EIO",
    };
    // Don't expose real host paths (including paths inside OS error messages).
    format!("{code}: filesystem operation failed")
}

pub(super) fn virtual_path(s: &str) -> Result<PathBuf, String> {
    if s.contains(['\\', ':', '\0']) {
        return Err("EACCES: invalid virtual path".into());
    }
    let mut p = PathBuf::new();
    for c in Path::new(s.trim_start_matches('/')).components() {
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
    match dir.metadata(path) {
        Ok(m) if !m.is_file() => return Err("ENOTSUP: not a regular file".into()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(ioerr(e)),
        _ => {}
    }
    // A trusted external actor may race path changes; nonblocking open
    // prevents a swapped Unix FIFO from indefinitely pinning a worker.
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = dir.open_with(path, options).map_err(ioerr)?;
    if !file.metadata().map_err(ioerr)?.is_file() {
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
pub(super) fn metadata_json(m: cap_std::fs::Metadata) -> Value {
    let millis = |t: Result<cap_std::time::SystemTime, std::io::Error>| {
        t.ok()
            .and_then(|t| t.into_std().duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.)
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
    }
    result
}
/// Bounded native codec for common one-shot operations. Streaming stays on
/// the shared JS implementation until a stateful native codec is justified.
fn codec(op: &str, args: &Value, input: Vec<u8>) -> TaskResult {
    use flate2::{
        read::{
            DeflateDecoder, DeflateEncoder, GzEncoder, MultiGzDecoder, ZlibDecoder, ZlibEncoder,
        },
        Compression,
    };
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
    root: Option<Dir>,
    files: FileTable,
    metrics: Arc<Metrics>,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    closed: AtomicBool,
}
impl Authority {
    fn allowed(&self, scope: &Scope) -> bool {
        !self.closed.load(Ordering::Acquire)
            && (scope.0 == CODEC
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
        let result = if op.starts_with("fs.fd.") {
            self.files.run(self.root.as_ref(), op, args, input)
        } else if op == "crypto.execute" {
            super::node_crypto::task(args, input, key)
        } else if op.starts_with("zlib.") {
            codec(op, args, input)
        } else if op == "dns.lookup" {
            let host = args[0].as_str().ok_or("EINVAL: hostname")?;
            let family = args[1].as_u64().unwrap_or(0);
            if !matches!(family, 0 | 4 | 6) {
                return Err("EINVAL: DNS family".into());
            }
            let mut addresses = Vec::new();
            for a in (host, 0)
                .to_socket_addrs()
                .map_err(|_| "ENOTFOUND: DNS lookup failed")?
            {
                let ip = a.ip();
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
            let p = virtual_path(args[0].as_str().ok_or("EINVAL: path required")?)?;
            match op {
                "fs.read" => {
                    let mut options = OpenOptions::new();
                    options.read(true);
                    bounded(open_regular(dir, &p, &mut options)?)
                }
                "fs.write" => {
                    let mut options = OpenOptions::new();
                    options.write(true).create(true);
                    let append = args[1].as_str() == Some("a") || args[1].as_str() == Some("ax");
                    match args[1].as_str().unwrap_or("w") {
                        "a" | "ax" => {
                            options.append(true);
                        }
                        "w" | "wx" => {
                            options.truncate(true);
                        }
                        _ => return Err("ENOTSUP: file open flags".into()),
                    }
                    if matches!(args[1].as_str(), Some("wx" | "ax")) {
                        options.create_new(true);
                    }
                    // Append budget is bounded by the resulting file length, not just each write.
                    if append
                        && dir
                            .metadata(&p)
                            .map(|m| m.len())
                            .unwrap_or(0)
                            .saturating_add(input.len() as u64)
                            > MAX_BINARY as u64
                    {
                        return Err("EFBIG: append budget".into());
                    }
                    open_regular(dir, &p, &mut options)?
                        .write_all(&input)
                        .map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.stat" | "fs.lstat" => {
                    let m = if op == "fs.lstat" {
                        dir.symlink_metadata(&p)
                    } else {
                        dir.metadata(&p)
                    }
                    .map_err(ioerr)?;
                    empty(metadata_json(m))
                }
                "fs.mkdir" => {
                    if args[1].as_bool() == Some(true) {
                        dir.create_dir_all(&p)
                    } else {
                        dir.create_dir(&p)
                    }
                    .map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.readdir" => {
                    let mut entries = Vec::new();
                    for e in dir.read_dir(&p).map_err(ioerr)? {
                        let e = e.map_err(ioerr)?;
                        let t = e.file_type().map_err(ioerr)?;
                        entries.push(json!({"name":e.file_name().to_string_lossy(),"file":t.is_file(),"directory":t.is_dir(),"symlink":t.is_symlink()}));
                        if entries.len() > 16384 {
                            return Err("EFBIG: directory entry budget".into());
                        }
                    }
                    empty(json!(entries))
                }
                "fs.unlink" => {
                    if p == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    dir.remove_file(&p).map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.rmdir" => {
                    if p == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    dir.remove_dir(&p).map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.rename" => {
                    let to = virtual_path(args[1].as_str().ok_or("EINVAL: destination")?)?;
                    if p == Path::new(".") || to == Path::new(".") {
                        return Err("EACCES: protected root".into());
                    }
                    dir.rename(&p, dir, &to).map_err(ioerr)?;
                    empty(Value::Null)
                }
                "fs.access" => {
                    dir.metadata(&p).map_err(ioerr)?;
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
impl NodeTasks {
    pub fn new(
        root: Option<&Path>,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        runtime: Handle,
        wake: Arc<Wake>,
        metrics: Arc<Metrics>,
    ) -> Result<Self, String> {
        let root = root
            .map(|root| {
                std::fs::create_dir_all(root).map_err(ioerr)?;
                Dir::open_ambient_dir(root, ambient_authority()).map_err(ioerr)
            })
            .transpose()?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            authority: Arc::new(Authority {
                root,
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
        if op == "dns.lookup" {
            let host = args[0]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 253 && !s.contains('\0'))
                .ok_or("EINVAL: DNS host")?;
            Ok((DNS_CAPABILITY.into(), Some(host.to_string())))
        } else if op == "crypto.execute" {
            Ok((CRYPTO.into(), None))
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
            } else if args[0] == "asym.generate" {
                4096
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
    }
}
