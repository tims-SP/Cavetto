//! Generation-owned virtual file descriptors. Real OS descriptors never cross
//! the JS boundary. Permission callbacks only mark/close or schedule cleanup;
//! they never call the PermissionEngine while its admission lock is held.
use super::{
    node_io::Metrics,
    node_tasks::{
        body, bounded, empty, file_path, ioerr, open_regular_mode, stat_json, PathSuffix, SyncMode,
        TaskResult, FS_CAPABILITY, MAX_BINARY,
    },
};
use cap_std::fs::{Dir, File, OpenOptions};
use cavetto_capability_gateway::DynamicPermissionEngine;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom, Write},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
};
use tokio::runtime::Handle;

const MAX_DESCRIPTORS: usize = 128;
const MAX_OFFSET: u64 = 1024 * 1024 * 1024; // Experimental logical write/resize limit, not an app quota.
static NEXT_DESCRIPTOR: AtomicU64 = AtomicU64::new(3);

pub(super) struct WasiOpen {
    pub(super) no_follow: bool,
    #[cfg(target_os = "linux")]
    pub(super) nonblock: bool,
}

struct TrackedFile {
    file: File,
    append: bool,
    #[cfg(target_os = "linux")]
    wasi_nonblock: bool,
    metrics: Arc<Metrics>,
}
impl Drop for TrackedFile {
    fn drop(&mut self) {
        self.metrics.active_files.fetch_sub(1, Ordering::AcqRel);
    }
}
struct Slot {
    file: Mutex<Option<TrackedFile>>,
    cancelled: AtomicBool,
    permission_id: OnceLock<String>,
    permissions: Weak<DynamicPermissionEngine>,
    generation: String,
    reservation: Arc<AtomicUsize>,
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.reservation.fetch_sub(1, Ordering::AcqRel);
    }
}
impl Slot {
    fn release(&self) {
        if let (Some(engine), Some(id)) = (self.permissions.upgrade(), self.permission_id.get()) {
            engine.release_generation_handle(id, &self.generation);
        }
    }
    fn revoke(self: &Arc<Self>, cleanup: &Arc<CleanupQueue>) {
        if self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        // Never execute an OS close or reenter the permission engine under
        // its admission lock. Detach an idle descriptor and enqueue it.
        let idle = match self.file.try_lock() {
            Ok(mut file) => Some(file.take()),
            Err(_) => None,
        };
        cleanup.enqueue(CleanupItem {
            slot: self.clone(),
            idle,
        });
    }
    fn get<R>(&self, f: impl FnOnce(&mut TrackedFile) -> Result<R, String>) -> Result<R, String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("EACCES: file handle revoked".into());
        }
        let mut guard = self.file.lock().map_err(|_| "EIO: file lock failed")?;
        if self.cancelled.load(Ordering::Acquire) {
            guard.take();
            return Err("EACCES: file handle revoked".into());
        }
        let result = f(guard.as_mut().ok_or("EBADF: file handle closed")?);
        if self.cancelled.load(Ordering::Acquire) {
            guard.take();
            return Err("EACCES: file handle revoked".into());
        }
        result
    }
}
struct CleanupItem {
    slot: Arc<Slot>,
    idle: Option<Option<TrackedFile>>,
}
#[derive(Default)]
struct CleanupState {
    running: bool,
    items: Vec<CleanupItem>,
}
struct CleanupQueue {
    runtime: Handle,
    state: Mutex<CleanupState>,
}
impl CleanupQueue {
    fn new(runtime: Handle) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            state: Mutex::new(CleanupState::default()),
        })
    }
    fn enqueue(self: &Arc<Self>, item: CleanupItem) {
        let start = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.items.push(item);
            if state.running {
                false
            } else {
                state.running = true;
                true
            }
        };
        if start {
            let cleanup = self.clone();
            self.runtime.spawn_blocking(move || loop {
                let mut batch = {
                    let mut state = cleanup.state.lock().unwrap_or_else(|e| e.into_inner());
                    if state.items.is_empty() {
                        state.running = false;
                        break;
                    }
                    std::mem::take(&mut state.items)
                };
                // Finish detached idle descriptors before waiting on in-flight OS I/O.
                batch.sort_by_key(|item| item.idle.is_none());
                for CleanupItem { slot, idle } in batch {
                    if let Some(file) = idle {
                        drop(file)
                    } else {
                        slot.file.lock().unwrap_or_else(|e| e.into_inner()).take();
                    }
                    slot.release();
                }
            });
        }
    }
}
pub(super) struct FileTable {
    slots: Mutex<HashMap<u64, Arc<Slot>>>,
    reservations: Arc<AtomicUsize>,
    permissions: Arc<DynamicPermissionEngine>,
    generation: String,
    cleanup: Arc<CleanupQueue>,
    metrics: Arc<Metrics>,
    closed: AtomicBool,
}

// Values from the virtual Linux ABI, never raw platform flags.
const CREAT: u64 = 64;
const EXCL: u64 = 128;
const NONBLOCK: u64 = 2048;
const DIRECTORY: u64 = 65536;
const NOFOLLOW: u64 = 131072;
const SYNC: u64 = 1052672;
const LINUX_LOOKUP: u64 = if cfg!(target_os = "linux") {
    NONBLOCK | DIRECTORY | NOFOLLOW
} else {
    0
};

fn flags(bits: u64) -> Result<(OpenOptions, bool, SyncMode), String> {
    const WR: u64 = 1;
    const RW: u64 = 2;
    const TRUNC: u64 = 512;
    const APPEND: u64 = 1024;
    const DSYNC: u64 = 4096;
    if bits & !(WR | RW | CREAT | EXCL | TRUNC | APPEND | SYNC | LINUX_LOOKUP) != 0
        || (bits & DIRECTORY != 0 && bits & (WR | RW | CREAT | TRUNC | APPEND) != 0)
        || !matches!(bits & SYNC, 0 | DSYNC | SYNC)
        || bits & 3 == 3
        || (bits & EXCL != 0 && bits & CREAT == 0)
        || (bits & 3 == 0 && bits & (TRUNC | APPEND | CREAT) != 0)
    {
        return Err("ENOTSUP: file open flag combination".into());
    }
    let mut o = OpenOptions::new();
    let append = bits & APPEND != 0;
    o.read(bits & 3 != WR)
        .write(bits & 3 != 0)
        .append(append)
        .truncate(bits & TRUNC != 0)
        .create(bits & CREAT != 0);
    let sync = match bits & SYNC {
        SYNC => SyncMode::All,
        DSYNC => SyncMode::Data,
        _ => SyncMode::None,
    };
    Ok((o, append, sync))
}
fn amount(v: &Value) -> Result<usize, String> {
    v.as_u64()
        .filter(|x| *x <= MAX_BINARY as u64)
        .map(|x| x as usize)
        .ok_or("EINVAL: file byte count exceeds operation budget".into())
}
fn position(v: &Value) -> Result<Option<u64>, String> {
    if v.is_null() {
        Ok(None)
    } else {
        v.as_u64()
            .filter(|x| *x <= 9_007_199_254_740_991)
            .map(Some)
            .ok_or("EINVAL: file position outside provider budget".into())
    }
}
fn at_position<T>(
    file: &mut File,
    pos: Option<u64>,
    op: impl FnOnce(&mut File) -> std::io::Result<T>,
) -> std::io::Result<T> {
    if let Some(pos) = pos {
        let old = file.stream_position()?;
        file.seek(SeekFrom::Start(pos))?;
        let result = op(file);
        let restore = file.seek(SeekFrom::Start(old));
        match (result, restore) {
            (Ok(v), Ok(_)) => Ok(v),
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    } else {
        op(file)
    }
}
fn check_write(f: &mut TrackedFile, pos: Option<u64>, len: usize) -> Result<(), String> {
    let start = if f.append {
        f.file.metadata().map_err(ioerr)?.len()
    } else {
        match pos {
            Some(p) => p,
            None => f.file.stream_position().map_err(ioerr)?,
        }
    };
    if start.checked_add(len as u64).is_none_or(|n| n > MAX_OFFSET) {
        return Err("EFBIG: logical file offset budget".into());
    }
    Ok(())
}

impl FileTable {
    pub(super) fn new(
        permissions: Arc<DynamicPermissionEngine>,
        generation: String,
        runtime: Handle,
        metrics: Arc<Metrics>,
    ) -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            reservations: Arc::new(AtomicUsize::new(0)),
            permissions,
            generation,
            cleanup: CleanupQueue::new(runtime),
            metrics,
            closed: AtomicBool::new(false),
        }
    }
    pub(super) fn open(
        &self,
        root: &Dir,
        p: &Value,
        flag: &Value,
        mode: &Value,
        wasi: Option<WasiOpen>,
    ) -> TaskResult {
        let (path, suffix) = file_path(p)?;
        if self.closed.load(Ordering::Acquire) {
            return Err("EACCES: generation closed".into());
        }
        let bits = flag.as_u64().ok_or("EINVAL: file flags")?;
        let (options, append, synchronous) = flags(bits)?;
        let mode = if mode.is_null() {
            0o666
        } else {
            mode.as_u64()
                .filter(|v| *v <= 0o777)
                .ok_or("EINVAL: file mode")? as u32
        };
        #[cfg(unix)]
        let mut options = {
            use cap_std::fs::OpenOptionsExt;
            let mut options = options;
            options.mode(mode);
            options
        };
        #[cfg(not(unix))]
        let _ = mode;
        let id = NEXT_DESCRIPTOR
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v < 9_007_199_254_740_991).then_some(v + 1)
            })
            .map_err(|_| "EMFILE: descriptor identity exhausted")?;
        let slot = {
            let mut slots = self.slots.lock().map_err(|_| "EIO: descriptor registry")?;
            slots.retain(|_, v| !v.cancelled.load(Ordering::Acquire));
            if self.closed.load(Ordering::Acquire) {
                return Err("EACCES: generation closed".into());
            }
            // A revoked slot still counts until the cleanup worker has
            // released its final Arc, even if the registry already purged it.
            if self.reservations.load(Ordering::Acquire) >= MAX_DESCRIPTORS {
                return Err("EMFILE: app descriptor budget".into());
            }
            self.reservations.fetch_add(1, Ordering::AcqRel);
            let slot = Arc::new(Slot {
                file: Mutex::new(None),
                cancelled: AtomicBool::new(false),
                permission_id: OnceLock::new(),
                permissions: Arc::downgrade(&self.permissions),
                generation: self.generation.clone(),
                reservation: self.reservations.clone(),
            });
            slots.insert(id, slot.clone());
            slot
        };
        let weak = Arc::downgrade(&slot);
        let cleanup = self.cleanup.clone();
        let opened = (|| -> Result<(), String> {
            let handle = self
                .permissions
                .register_session_handle(
                    FS_CAPABILITY,
                    &self.generation,
                    "node.file",
                    Arc::new(move || {
                        if let Some(slot) = weak.upgrade() {
                            slot.revoke(&cleanup)
                        }
                    }),
                )
                .map_err(|error| error.to_string())?;
            slot.permission_id
                .set(handle)
                .map_err(|_| "EIO: duplicate permission handle")?;
            if slot.cancelled.load(Ordering::Acquire) {
                return Err("EACCES: file grant revoked".into());
            }
            // A read-only directory descriptor shares the generation and
            // permission lifetime of a regular fd. Resolve it under the same
            // directory capability, without exposing an ambient OS fd.
            let no_follow = bits & NOFOLLOW != 0 || wasi.as_ref().is_some_and(|o| o.no_follow);
            let directory_flags = if cfg!(target_os = "linux") {
                LINUX_LOOKUP | SYNC
            } else {
                0
            };
            let directory = if wasi.is_none() && bits & !directory_flags == 0 {
                let metadata = if no_follow {
                    root.symlink_metadata(&path)
                } else {
                    root.metadata(&path)
                };
                if bits & DIRECTORY != 0 || suffix != PathSuffix::None {
                    if !metadata.map_err(ioerr)?.is_dir() {
                        return Err("ENOTDIR: directory required".into());
                    }
                    true
                } else {
                    metadata.is_ok_and(|m| m.is_dir())
                }
            } else if suffix != PathSuffix::None {
                return Err(suffix.regular_error(root, &path, bits & CREAT != 0));
            } else {
                false
            };
            let file = if directory {
                // cap-std directory capabilities may use O_PATH on Linux.
                // fsync needs a readable directory fd, still scoped to root.
                #[cfg(target_os = "linux")]
                {
                    use cap_std::fs::OpenOptionsExt;
                    options.custom_flags(libc::O_DIRECTORY | synchronous.open_flags(no_follow));
                    root.open_with(&path, &options).map_err(ioerr)?
                }
                #[cfg(not(target_os = "linux"))]
                File::from_std(root.open_dir(&path).map_err(ioerr)?.into_std_file())
            } else {
                open_regular_mode(
                    root,
                    &path,
                    &mut options,
                    synchronous,
                    no_follow,
                    bits & EXCL != 0,
                )?
            };
            let mut guard = slot.file.lock().map_err(|_| "EIO: file lock")?;
            if slot.cancelled.load(Ordering::Acquire) {
                return Err("EACCES: file grant revoked".into());
            }
            let n = self.metrics.active_files.fetch_add(1, Ordering::AcqRel) + 1;
            self.metrics.peak_files.fetch_max(n, Ordering::Relaxed);
            *guard = Some(TrackedFile {
                file,
                append,
                #[cfg(target_os = "linux")]
                wasi_nonblock: bits & NONBLOCK != 0 || wasi.as_ref().is_some_and(|o| o.nonblock),
                metrics: self.metrics.clone(),
            });
            Ok(())
        })();
        if let Err(e) = opened {
            if let Ok(mut slots) = self.slots.lock() {
                slots.remove(&id);
            }
            slot.cancelled.store(true, Ordering::Release);
            if let Ok(mut f) = slot.file.lock() {
                f.take();
            }
            slot.release();
            return Err(e);
        }
        if slot.cancelled.load(Ordering::Acquire) {
            // Cancellation owns cleanup and registry release.
            return Err("EACCES: file grant revoked".into());
        }
        empty(json!(id))
    }
    fn close(&self, id: u64) -> TaskResult {
        let slot = self
            .slots
            .lock()
            .map_err(|_| "EIO: descriptor registry")?
            .remove(&id)
            .ok_or("EBADF: invalid file descriptor")?;
        if slot.cancelled.swap(true, Ordering::AcqRel) {
            return Err("EBADF: file already revoked".into());
        }
        slot.file.lock().map_err(|_| "EIO: file lock")?.take();
        slot.release();
        empty(Value::Null)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn advise(file: &File, args: &Value) -> TaskResult {
        let offset = args[1]
            .as_u64()
            .filter(|x| *x <= MAX_OFFSET)
            .ok_or("EINVAL: advise offset")?;
        let length = args[2]
            .as_u64()
            .filter(|x| *x <= MAX_OFFSET)
            .ok_or("EINVAL: advise length")?;
        let advice = match args[3].as_u64().ok_or("EINVAL: advise hint")? {
            0 => rustix::fs::Advice::Normal,
            1 => rustix::fs::Advice::Sequential,
            2 => rustix::fs::Advice::Random,
            3 => rustix::fs::Advice::WillNeed,
            4 => rustix::fs::Advice::DontNeed,
            5 => rustix::fs::Advice::NoReuse,
            _ => return Err("EINVAL: advise hint".into()),
        };
        rustix::fs::fadvise(file, offset, std::num::NonZeroU64::new(length), advice)
            .map_err(|e| ioerr(std::io::Error::from(e)))?;
        empty(Value::Null)
    }
    pub(super) fn run(
        &self,
        root: Option<&Dir>,
        op: &str,
        args: &Value,
        input: Vec<u8>,
    ) -> TaskResult {
        if op == "fs.fd.open" {
            return self.open(
                root.ok_or("EACCES: app storage unavailable")?,
                &args[0],
                &args[1],
                &args[2],
                None,
            );
        }
        let id = args[0].as_u64().ok_or("EBADF: invalid file descriptor")?;
        if op == "fs.fd.close" {
            return self.close(id);
        }
        let slot = self
            .slots
            .lock()
            .map_err(|_| "EIO: descriptor registry")?
            .get(&id)
            .cloned()
            .ok_or("EBADF: invalid file descriptor")?;
        slot.get(|f| match op {
            "fs.fd.read" => {
                let n = amount(&args[1])?;
                let pos = position(&args[2])?;
                let mut buf = vec![0; n];
                // Positioned read avoids seek offset limits and preserves the cursor.
                #[cfg(unix)]
                let n = match pos {
                    Some(offset) => cap_std::fs::FileExt::read_at(&f.file, &mut buf, offset),
                    None => f.file.read(&mut buf),
                }
                .map_err(ioerr)?;
                #[cfg(not(unix))]
                let n = at_position(&mut f.file, pos, |file| file.read(&mut buf)).map_err(ioerr)?;
                buf.truncate(n);
                body(buf)
            }
            "fs.fd.write" => {
                let pos = position(&args[1])?;
                check_write(f, pos, input.len())?;
                let n = at_position(&mut f.file, pos, |file| file.write(&input)).map_err(ioerr)?;
                empty(json!(n))
            }
            "fs.fd.readFile" => {
                if f.file.metadata().map_err(ioerr)?.is_dir() {
                    return Err("EISDIR: illegal operation on a directory".into());
                }
                bounded(&mut f.file)
            }
            "fs.fd.writeFile" => {
                check_write(f, None, input.len())?;
                f.file.write_all(&input).map_err(ioerr)?;
                empty(Value::Null)
            }
            #[cfg(unix)]
            "fs.fd.chmod" | "fs.fd.chown" | "fs.fd.utimes" => super::node_tasks::edit_metadata(&f.file, op, args),
            "fs.fd.stat" => empty(stat_json(
                f.file.metadata().map_err(ioerr)?,
                args[1].as_bool() == Some(true),
            )),
            #[cfg(target_os = "linux")]
            "fs.fd.status" => {
                if !f.file.metadata().map_err(ioerr)?.is_file() {
                    return Err("EINVAL: status requires a regular file".into());
                }
                let host = rustix::fs::fcntl_getfl(&f.file).map_err(|e| ioerr(std::io::Error::from(e)))?;
                // Linux uvwasi reports the low 16 bits of F_GETFL. The host
                // forces NONBLOCK during open, independently of the guest flag.
                let mut visible = 0x8000 | (host.bits() & 3);
                if host.contains(rustix::fs::OFlags::DSYNC) {
                    visible |= 4096;
                }
                if f.append {
                    visible |= 1024;
                }
                if f.wasi_nonblock {
                    visible |= 2048;
                }
                empty(json!(visible))
            }
            #[cfg(target_os = "linux")]
            "fs.fd.setFlags" => {
                if !f.file.metadata().map_err(ioerr)?.is_file() {
                    return Err("EINVAL: setFlags requires a regular file".into());
                }
                let requested = args[1]
                    .as_u64()
                    .filter(|v| *v <= u16::MAX as u64)
                    .ok_or("EINVAL: file flags")? as u16;
                let mut flags = rustix::fs::fcntl_getfl(&f.file).map_err(|e| ioerr(std::io::Error::from(e)))?;
                // Do not forward arbitrary WASI bits or remove mandatory host flags.
                flags.set(rustix::fs::OFlags::APPEND, requested & 1 != 0);
                rustix::fs::fcntl_setfl(&f.file, flags).map_err(|e| ioerr(std::io::Error::from(e)))?;
                f.append = flags.contains(rustix::fs::OFlags::APPEND);
                f.wasi_nonblock = requested & 4 != 0;
                empty(Value::Null)
            }
            "fs.fd.allocate" => {
                let offset = args[1]
                    .as_u64()
                    .filter(|x| *x <= MAX_OFFSET)
                    .ok_or("EFBIG: allocate offset budget")?;
                let length = args[2]
                    .as_u64()
                    .ok_or("EINVAL: allocate length")?;
                let end = offset
                    .checked_add(length)
                    .filter(|n| *n <= MAX_OFFSET)
                    .ok_or("EFBIG: allocate budget")?;
                let meta = f.file.metadata().map_err(ioerr)?;
                if !meta.is_file() {
                    return Err("EINVAL: allocate requires a regular file".into());
                }
                // uvwasi extends the logical file and leaves its current position intact.
                if end > meta.len() {
                    #[cfg(unix)]
                    {
                        use cap_std::fs::MetadataExt;
                        if meta.nlink() != 1 {
                            return Err("EACCES: linked file".into());
                        }
                    }
                    f.file.set_len(end).map_err(ioerr)?;
                }
                empty(Value::Null)
            }
            #[cfg(target_os = "linux")]
            "fs.fd.advise" => Self::advise(&f.file, args),
            "fs.fd.truncate" => {
                let size = args[1]
                    .as_u64()
                    .filter(|x| *x <= MAX_OFFSET)
                    .ok_or("EFBIG: resize budget")?;
                f.file.set_len(size).map_err(ioerr)?;
                empty(Value::Null)
            }
            "fs.fd.seek" => {
                let offset = args[1]
                    .as_str()
                    .ok_or("EINVAL: seek offset")?
                    .parse::<i64>()
                    .map_err(|_| "EINVAL: seek offset")?;
                let whence = args[2].as_u64().ok_or("EINVAL: seek whence")?;
                let target = match whence {
                    0 if offset >= 0 => SeekFrom::Start(offset as u64),
                    0 => return Err("EINVAL: negative seek offset".into()),
                    1 => SeekFrom::Current(offset),
                    2 => SeekFrom::End(offset),
                    _ => return Err("EINVAL: seek whence".into()),
                };
                let actual_position = f.file.seek(target).map_err(ioerr)?;
                empty(json!(actual_position.to_string()))
            }
            "fs.fd.sync" => {
                f.file.sync_all().map_err(ioerr)?;
                empty(Value::Null)
            }
            "fs.fd.datasync" => {
                f.file.sync_data().map_err(ioerr)?;
                empty(Value::Null)
            }
            _ => Err("ENOTSUP: descriptor operation".into()),
        })
    }
    pub(super) fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        let slots = match self.slots.lock() {
            Ok(mut slots) => std::mem::take(&mut *slots),
            Err(_) => return,
        };
        for (_, slot) in slots {
            slot.revoke(&self.cleanup)
        }
    }
}
