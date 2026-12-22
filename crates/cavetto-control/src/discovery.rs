//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME, CON-SESSION-LEASE)
//! Publish public connection metadata separately from an ephemeral, user-private
//! CLI credential. A launcher path is never used to locate or name the secret.

mod ownership;
use super::{is_pid_alive, RuntimeReadyDescriptor};
use ownership::Record;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const MAX_RECORD: u64 = 64 * 1024;
const READY_SCHEMA: &str = "cavetto-runtime-ready/v1";
const SECRET_SCHEMA: &str = "cavetto-local-control/v1";
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Store discovery records per user even when no desktop session is active.
pub fn runtime_dir() -> PathBuf {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    if let Some(path) = absolute("XDG_RUNTIME_DIR") {
        return path.join("cavetto");
    }
    #[cfg(windows)]
    if let Some(path) = absolute("LOCALAPPDATA") {
        return path.join("Cavetto").join("Run");
    }
    if let Some(path) = absolute("HOME") {
        return path.join(".cache").join("cavetto").join("run");
    }
    // Application containers without a login shell supply their own temp dir.
    // Require owner-only access to all secrets, even on this fallback path.
    env::temp_dir().join("cavetto-run")
}

pub fn default_ready_dir() -> PathBuf {
    runtime_dir().join("targets")
}

fn ensure_directory(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(io::Error::other(
            "expected a directory, without redirection",
        ));
    }
    Ok(())
}

/// Replace exactly one local record. No traversal of an existing file symlink,
/// and readers either see the previous complete JSON document or its replacement.
///
/// # Errors
/// Returns filesystem errors, including a conflicting link or directory.
pub fn write_private_record(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish_file(path, bytes, false).map(drop)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn publish_file(path: &Path, bytes: &[u8], retain: bool) -> io::Result<Option<fs::File>> {
    let parent = parent(path);
    ensure_directory(parent)?;
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other("refusing a redirected record"))
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = fs::OpenOptions::new();
    options.read(retain).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    for _ in 0..32 {
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".cavetto-{}-{seq}.tmp", std::process::id()));
        let mut file = match options.open(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = (|| {
            file.write_all(bytes)?;
            file.flush()?;
            // One-shot records still close the writer before publication.
            let held = if retain {
                Some(ownership::retain(file, &tmp)?)
            } else {
                drop(file);
                None
            };
            fs::rename(&tmp, path)?;
            Ok(held)
        })();
        if result.is_err() {
            remove_record(&tmp);
        }
        return result;
    }
    Err(io::Error::other("cannot stage a private record"))
}

fn remove_record(path: &Path) {
    if let Err(e) = fs::remove_file(path) {
        if e.kind() != io::ErrorKind::NotFound {
            eprintln!("cannot remove {}: {e}", path.display());
        }
    }
}

fn read_record<T: serde::de::DeserializeOwned>(path: &Path, private: bool) -> Option<T> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || !(1..=MAX_RECORD).contains(&meta.len()) {
        return None;
    }
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
            return None;
        }
        #[cfg(target_os = "linux")]
        if meta.uid() != fs::metadata("/proc/self").ok()?.uid() {
            return None;
        }
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_RECORD + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_RECORD {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn descriptor(path: &Path) -> Option<RuntimeReadyDescriptor> {
    let desc: RuntimeReadyDescriptor = read_record(path, false)?;
    (desc.schema == READY_SCHEMA).then_some(desc)
}

/// Read one local descriptor, excluding exited targets and unrelated data.
pub fn load_ready_file(path: &Path) -> Option<RuntimeReadyDescriptor> {
    descriptor(path).filter(|d| is_pid_alive(d.pid))
}

/// Literal local addresses only. Never resolve a hostname from a ready file.
pub fn is_local_endpoint(endpoint: &str) -> bool {
    let url = endpoint.trim_end_matches('/');
    let Some(address) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    address
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_loopback() && a.port() != 0)
}

#[derive(Serialize, Deserialize)]
struct Credential {
    schema: String,
    pid: u32,
    session_id: String,
    runtime_process_instance_id: String,
    rpc_endpoint: String,
    token: String,
}

impl Credential {
    fn matches(&self, d: &RuntimeReadyDescriptor) -> bool {
        self.schema == SECRET_SCHEMA
            && self.pid == d.pid
            && self.session_id == d.session_id
            && self.runtime_process_instance_id == d.runtime_process_instance_id
            && self.rpc_endpoint == d.rpc_endpoint
    }
}

fn credential_path(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("target-{pid}.key"))
}

/// Only a live registered server may receive its auto-generated token.
pub fn local_credential(desc: &RuntimeReadyDescriptor) -> Option<String> {
    credential_in(&default_ready_dir(), desc)
}

fn credential_in(dir: &Path, d: &RuntimeReadyDescriptor) -> Option<String> {
    if !is_local_endpoint(&d.rpc_endpoint) || !is_pid_alive(d.pid) {
        return None;
    }
    let key: Credential = read_record(&credential_path(dir, d.pid), true)?;
    let registered = load_ready_file(&dir.join(format!("target-{}.json", d.pid)))?;
    (key.matches(d) && key.matches(&registered)).then_some(key.token)
}

fn unpublish(path: &Path, desc: &RuntimeReadyDescriptor) {
    if descriptor(path).is_some_and(|d| {
        d.pid == desc.pid
            && d.session_id == desc.session_id
            && d.runtime_process_instance_id == desc.runtime_process_instance_id
            && d.rpc_endpoint == desc.rpc_endpoint
    }) {
        remove_record(path);
    }
}

fn forget_key(path: &Path, desc: &RuntimeReadyDescriptor) {
    if read_record::<Credential>(path, true).is_some_and(|key| key.matches(desc)) {
        remove_record(path);
    }
}

// Linux and macOS support advisory locks on a directory. Serialize the
// ownership check with publication, without leaving a sidecar at the
// operator's chosen ready path. Avoid blocking across two distinct folders.
#[cfg(unix)]
fn publication_locks(paths: &[PathBuf]) -> io::Result<Vec<fs::File>> {
    use std::os::unix::fs::MetadataExt;
    let mut directories = std::collections::BTreeMap::new();
    for path in paths {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        ensure_directory(parent)?;
        let dir = fs::File::open(parent)?;
        let meta = dir.metadata()?;
        directories.insert((meta.dev(), meta.ino()), dir);
    }
    let mut held = Vec::with_capacity(directories.len());
    for dir in directories.into_values() {
        dir.try_lock()?;
        held.push(dir);
    }
    Ok(held)
}

/// Keep this registration alive for the duration of the control server.
#[must_use]
pub struct ControlPublication {
    records: Vec<Record>,
}

impl Drop for ControlPublication {
    fn drop(&mut self) {
        for record in self.records.drain(..).rev() {
            if record.retire().is_err() {
                eprintln!("Control record cleanup incomplete.");
            }
        }
    }
}

impl ControlPublication {
    /// Publish a target and, for automatic local authentication only, a private credential.
    ///
    /// # Errors
    /// Returns errors for invalid identities, active owners, or unwritable files.
    pub fn register(
        desc: &RuntimeReadyDescriptor,
        explicit: Option<&Path>,
        token: Option<String>,
    ) -> io::Result<Self> {
        Self::publish_in(&default_ready_dir(), desc, explicit, token)
    }

    /// Publish to a platform-specific private directory, e.g. Android filesDir.
    ///
    /// # Errors
    /// Returns errors for invalid identities, active owners, or unwritable files.
    pub fn publish_in(
        dir: &Path,
        desc: &RuntimeReadyDescriptor,
        explicit: Option<&Path>,
        token: Option<String>,
    ) -> io::Result<Self> {
        if desc.pid != std::process::id() || desc.schema != READY_SCHEMA {
            return Err(io::Error::other("not this process's ready descriptor"));
        }
        let mut state = Self { records: vec![] };
        let reg = dir.join(format!("target-{}.json", desc.pid));
        let key = credential_path(dir, desc.pid);
        let mut paths = vec![reg];
        if let Some(path) = explicit {
            if path == key {
                return Err(io::Error::other(
                    "ready path conflicts with private metadata",
                ));
            }
            if path != paths[0] {
                paths.push(path.to_path_buf());
            }
        }
        #[cfg(unix)]
        let _locks = publication_locks(&paths)?;
        for path in &paths {
            if path.try_exists()? {
                let old = descriptor(path).ok_or_else(|| {
                    io::Error::other(format!(
                        "refusing to overwrite unrelated file {}",
                        path.display()
                    ))
                })?;
                if old.pid != desc.pid && is_pid_alive(old.pid) {
                    return Err(io::Error::other(format!(
                        "{} belongs to another running target",
                        path.display()
                    )));
                }
            }
        }
        let payload = serde_json::to_vec_pretty(&desc.connection_info())?;
        if payload.len() as u64 > MAX_RECORD {
            return Err(io::Error::other("discovery metadata too large"));
        }
        if let Some(token) = token {
            if !is_local_endpoint(&desc.rpc_endpoint)
                || token.is_empty()
                || token.len() > 1024
                || !token.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(io::Error::other(
                    "private discovery credentials require a loopback target",
                ));
            }
            let record = Credential {
                schema: SECRET_SCHEMA.into(),
                pid: desc.pid,
                session_id: desc.session_id.clone(),
                runtime_process_instance_id: desc.runtime_process_instance_id.clone(),
                rpc_endpoint: desc.rpc_endpoint.clone(),
                token,
            };
            state
                .records
                .push(Record::publish(key, serde_json::to_vec(&record)?)?);
        }
        for path in paths {
            state.records.push(Record::publish(path, payload.clone())?);
        }
        Ok(state)
    }
}

/// Compatibility for consumers managing the lifetime of non-secret records.
///
/// # Errors
/// Refuses to overwrite unrelated or redirected files.
pub fn write_ready_descriptor(
    desc: &RuntimeReadyDescriptor,
    explicit: Option<&Path>,
) -> io::Result<Vec<PathBuf>> {
    let mut state = ControlPublication::register(desc, explicit, None)?;
    Ok(state.records.drain(..).map(|record| record.path).collect())
}

pub fn discover_ready_targets(dir: &Path, prune: bool) -> Vec<RuntimeReadyDescriptor> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(d) = descriptor(&path) else {
            continue;
        };
        if is_pid_alive(d.pid) {
            out.push(d);
        } else if prune && entry.file_name() == format!("target-{}.json", d.pid).as_str() {
            unpublish(&path, &d);
            forget_key(&credential_path(dir, d.pid), &d);
        }
    }
    out.sort_by(|a, b| b.written_at_utc.cmp(&a.written_at_utc));
    out
}

#[cfg(test)]
mod tests;
