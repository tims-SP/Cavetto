//! Bounded native filesystem/DNS jobs. The Node layer never receives a real
//! host path or a raw directory descriptor. Admission and result delivery use
//! the same generation Permission Engine as TCP.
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
pub const MAX_BINARY: usize = 8 * 1024 * 1024;
const MAX_TASKS: usize = 8;
const CODEC: &str = "compute.zlib";
type Scope = (String, Option<String>);
struct ResultData {
    value: Value,
    bytes: Option<Vec<u8>>,
}
type TaskResult = Result<ResultData, String>;

fn ioerr(e: std::io::Error) -> String {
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

fn virtual_path(s: &str) -> Result<PathBuf, String> {
    if s.contains(['\\', ':', '\0']) {
        return Err("EACCES: invalid virtual path".into());
    }
    let mut p = PathBuf::new();
    for c in Path::new(s.trim_start_matches('/')).components() {
        match c {
            Component::Normal(n) => p.push(n),
            Component::CurDir => {}
            _ => return Err("EACCES: path escapes app storage".into()),
        }
    }
    if p.as_os_str().is_empty() {
        p.push(".");
    }
    Ok(p)
}
fn empty(value: Value) -> TaskResult {
    Ok(ResultData { value, bytes: None })
}
fn body(bytes: Vec<u8>) -> TaskResult {
    Ok(ResultData {
        value: Value::Null,
        bytes: Some(bytes),
    })
}
fn bounded(mut f: impl Read) -> TaskResult {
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
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    closed: AtomicBool,
}
impl Authority {
    fn allowed(&self, scope: &Scope) -> bool {
        !self.closed.load(Ordering::Acquire)
            && (scope.0 == CODEC
                || self
                    .permissions
                    .evaluate(&self.ctx, &scope.0, scope.1.as_deref(), None, false)
                    .allowed)
    }
    fn run(&self, op: &str, args: &Value, input: Vec<u8>, scope: &Scope) -> TaskResult {
        if !self.allowed(scope) {
            return Err("EACCES: capability not granted".into());
        }
        let result = if op.starts_with("zlib.") {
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
                "fs.read" => bounded(dir.open(&p).map_err(ioerr)?),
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
                    dir.open_with(&p, &options)
                        .map_err(ioerr)?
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
                    let millis = |t: Result<cap_std::time::SystemTime, std::io::Error>| {
                        t.ok()
                            .and_then(|t| t.into_std().duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs_f64() * 1000.)
                            .unwrap_or(0.)
                    };
                    empty(
                        json!({"size":m.len(),"file":m.is_file(),"directory":m.is_dir(),"symlink":m.file_type().is_symlink(),"mtimeMs":millis(m.modified()),"atimeMs":millis(m.accessed()),"birthtimeMs":millis(m.created())}),
                    )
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
}
pub struct NodeTasks {
    authority: Arc<Authority>,
    runtime: Handle,
    wake: Arc<Wake>,
    metrics: Arc<Metrics>,
    tx: mpsc::Sender<Pending>,
    rx: mpsc::Receiver<Pending>,
    pending: usize,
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
        } else if op.starts_with("zlib.") {
            Ok((CODEC.into(), None))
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
        let ResultData { value, bytes } = result?;
        let len = bytes.as_ref().map(Vec::len);
        if let Some(bytes) = bytes {
            if self.data.len() >= MAX_TASKS {
                return Err("ENOBUFS: unread task results".into());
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
        if input.len() > MAX_BINARY {
            return Err("EFBIG: task input budget".into());
        }
        let scope = Self::scope(&op, &args)?;
        if !self.authority.allowed(&scope) {
            return Err("EACCES: capability not granted".into());
        }
        if !async_job {
            let result = self.authority.run(&op, &args, input, &scope);
            return self.deliver(id, scope, result);
        }
        if self.pending + self.data.len() >= MAX_TASKS {
            return Err("ENOBUFS: native task budget".into());
        }
        self.pending += 1;
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let authority = self.authority.clone();
        let metrics = self.metrics.clone();
        metrics.active_tasks.fetch_add(1, Ordering::Relaxed);
        self.runtime.spawn_blocking(move || {
            let result = authority.run(&op, &args, input, &scope);
            metrics.active_tasks.fetch_sub(1, Ordering::Relaxed);
            if tx.send(Pending { id, scope, result }).is_ok() {
                wake.notify()
            }
        });
        Ok(Value::Null)
    }
    pub fn poll(&mut self, out: &mut Vec<Value>) {
        while let Ok(Pending { id, scope, result }) = self.rx.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            let result = match self.deliver(id, scope, result) {
                Ok(v) => json!({"ok":v}),
                Err(e) => json!({"error":e}),
            };
            out.push(json!(["task", id, result]));
        }
    }
    pub fn take(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        let (scope, buf) = self.data.remove(&id)?;
        (buf.len() == n && self.authority.allowed(&scope)).then_some(buf)
    }
}
impl Drop for NodeTasks {
    fn drop(&mut self) {
        self.authority.closed.store(true, Ordering::Release);
    }
}
