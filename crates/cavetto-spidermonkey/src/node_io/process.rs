//! Linux-only execution of a trusted, non-daemonizing host command.
//! The application supplies a logical name and an exact argv match, never
//! an executable path, input stream, working directory or environment.
use super::{
    DynamicPermissionEngine, Event, ExecutionContext, Metrics, NodeIo, TaskReference,
    PROCESS_CAPABILITY,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rustix::process::{kill_process_group, Pid, Signal};
use serde_json::{json, Value};
use std::{
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    sync::{mpsc, watch},
};

pub(super) const MAX_CHILDREN: usize = 4;
const MAX_PIPE: usize = 256 * 1024;
const MAX_MS: u64 = 5000;
const OUTPUT_LIMIT: &str = "ERR_CHILD_PROCESS_STDIO_MAXBUFFER";

// Worker calls only receive an exact-entry grant. This launcher shares the
// generation's quota, revocation registry and reactor, never its JS queue.
pub(super) struct Launcher {
    runtime: tokio::runtime::Handle,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    metrics: Arc<Metrics>,
    slots: Arc<tokio::sync::Semaphore>,
}

// Keep the trusted bootstrap private to one parent generation. Only a file
// in a fresh command directory is handed off, never a live JS object or VM.
struct EntryBootstrap {
    cache: Arc<crate::stencil::StencilCache>,
    _directory: tempfile::TempDir,
}

impl EntryBootstrap {
    fn new() -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("cavetto-entry-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let cache = crate::stencil::StencilCache::in_directory(
            directory.path().to_owned(),
            &crate::spidermonkey::version(),
        );
        Ok(Self {
            cache: Arc::new(cache),
            _directory: directory,
        })
    }
}

pub(crate) struct WorkerEntry {
    compiled: Option<EntryBootstrap>,
    launcher: Launcher,
    bootstrap: String,
    source: String,
    argv: Vec<String>,
}

struct LaunchSource<'a> {
    bootstrap: &'a str,
    source: &'a str,
    argv: &'a [String],
    compiled: Option<&'a EntryBootstrap>,
}

struct Pending {
    running: Running,
    pid: Option<u32>,
    work: std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send>>,
}

pub(super) struct Running {
    _permit: tokio::sync::OwnedSemaphorePermit,
    reference: TaskReference,
    handle: String,
    signals: mpsc::Sender<Signal>,
}

impl Running {
    pub(super) fn finish(self, io: &Launcher, result: Value) -> Value {
        let active = io.permissions.is_handle_active(&self.handle);
        io.permissions
            .release_generation_handle(&self.handle, &io.ctx.generation_id);
        if active {
            result
        } else {
            json!({"error":"EACCES"})
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ClusterRole {
    Worker { listen: bool },
    Primary,
    NestedWorker,
}

struct Group {
    inherited_group: bool,
    child: Child,
    stdout_file: Option<std::fs::File>,
    _directory: tempfile::TempDir,
}
impl Group {
    fn stop(&mut self) -> io::Result<()> {
        // id() becomes None after reaping. Never signal a reusable process id.
        if let Some(pid) = self.child.id().and_then(|id| Pid::from_raw(id as i32)) {
            if self.inherited_group || kill_process_group(pid, Signal::KILL).is_err() {
                // The process may have exited concurrently. The fallback
                // targets just the child and kill_on_drop retries on shutdown.
                return self.child.start_kill();
            }
        }
        Ok(())
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        if self.stop().is_err() {
            // Drop the child immediately, activating Tokio's kill_on_drop.
            return;
        }
    }
}

// The buffers outlive both read futures. try_join! drops the other future
// immediately on overflow, but bytes already read from it still belong to
// this launch and are delivered only after Running::finish checks the grant.
#[derive(Default)]
struct Capture {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

async fn read(
    pipe: &mut (impl AsyncRead + Unpin),
    output: &mut Vec<u8>,
    limit: usize,
) -> io::Result<()> {
    pipe.take((limit + 1) as u64).read_to_end(output).await?;
    if output.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(())
}

// The other pipe may already hold data even if the first poll overflowed.
// After reaping, take only immediately available bytes. A descendant holding
// the writer open must never extend a command's wait deadline.
fn retain_ready(pipe: Option<impl AsyncRead + Unpin>, output: &mut Vec<u8>, limit: usize) {
    use futures_util::FutureExt;
    if let Some(pipe) = pipe {
        let remaining = limit.saturating_sub(output.len());
        let mut tail = pipe.take(remaining as u64);
        let _ = tail.read_to_end(output).now_or_never();
    }
}

impl Capture {
    fn finish(
        mut self,
        status: std::process::ExitStatus,
        file: Option<std::fs::File>,
        limit: usize,
    ) -> io::Result<Value> {
        // /cavetto stages stdout for fsync. Only rewind after wait(), even
        // when a stderr overflow forced termination before the normal wait.
        if let Some(mut file) = file {
            use std::io::{Read, Seek};
            file.rewind()?;
            file.take((limit + 1) as u64).read_to_end(&mut self.stdout)?;
        }
        let overflow = if self.stderr.len() > limit {
            Some("stderr")
        } else if self.stdout.len() > limit {
            Some("stdout")
        } else {
            None
        };
        self.stdout.truncate(limit);
        self.stderr.truncate(limit);
        let mut result = json!({
            "code": status.code(),
            "signal": status.signal(),
            "stdout": STANDARD.encode(self.stdout),
            "stderr": STANDARD.encode(self.stderr),
        });
        if let Some(stream) = overflow {
            result["error"] = json!(OUTPUT_LIMIT);
            result["overflow"] = json!(stream);
        }
        Ok(result)
    }
}

async fn run(
    mut group: Group,
    mut signals: mpsc::Receiver<Signal>,
    mut cancel: watch::Receiver<Option<&'static str>>,
    timeout: Duration,
    limit: usize,
) -> Value {
    let pid = group.child.id();
    let inherited_group = group.inherited_group;
    let mut stdout = group.child.stdout.take();
    let mut stderr = group.child.stderr.take();
    let mut capture = Capture::default();
    let result = {
        let work = async {
            let error_pipe = stderr.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
            tokio::try_join!(
                async {
                    match stdout.as_mut() {
                        Some(pipe) => read(pipe, &mut capture.stdout, limit).await,
                        None => Ok(()),
                    }
                },
                read(error_pipe, &mut capture.stderr, limit)
            )?;
            group.child.wait().await
        };
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline, work);
        loop {
            tokio::select! {
                biased;
                change = cancel.wait_for(|reason| reason.is_some()) =>
                    break Err(change.ok().and_then(|reason| *reason).unwrap_or("ECANCELED")),
                _ = &mut deadline => break Err("ETIMEDOUT"),
                signal = signals.recv() => {
                    let Some(signal) = signal else { break Err("ECANCELED") };
                    // The wait future is only polled here. A completed wait
                    // leaves this loop before any later signal can reuse a PID.
                    if let Some(group_id) = pid.and_then(|n| Pid::from_raw(n as i32)) {
                        let result=if inherited_group { rustix::process::kill_process(group_id,signal) }
                            else { kill_process_group(group_id, signal) };
                        if let Err(error) = result {
                            if error != rustix::io::Errno::SRCH { break Err("EIO"); }
                        }
                    }
                }
                result = &mut work => break result.map_err(|e| if e.kind()==io::ErrorKind::FileTooLarge {
                    OUTPUT_LIMIT
                } else { "EIO" }),
            }
        }
    };
    let status = match result {
        Ok(status) => status,
        Err(reason) => {
            if group.stop().is_err() {
                return json!({"error":"EIO", "pid":pid});
            }
            let Ok(status) = group.child.wait().await else {
                return json!({"error":"EIO", "pid":pid});
            };
            if reason != OUTPUT_LIMIT {
                return json!({"error":reason, "pid":pid});
            }
            if capture.stdout.len() > limit {
                retain_ready(stderr, &mut capture.stderr, limit);
            } else if capture.stderr.len() > limit {
                retain_ready(stdout, &mut capture.stdout, limit);
            } else {
                return json!({"error":"EIO", "pid":pid});
            }
            status
        }
    };
    let mut result = capture
        .finish(status, group.stdout_file.take(), limit)
        .unwrap_or_else(|_| json!({"error":"EIO"}));
    drop(group);
    result["pid"] = json!(pid);
    result
}

impl NodeIo {
    pub(super) fn launcher(&self) -> Launcher {
        Launcher {
            runtime: self.runtime.clone(),
            permissions: self.permissions.clone(),
            ctx: self.ctx.clone(),
            metrics: self.metrics.clone(),
            slots: self.process_slots.clone(),
        }
    }

    pub(crate) fn worker_entry(
        &self,
        bootstrap: &str,
        source: &str,
        argv: &[String],
    ) -> Arc<WorkerEntry> {
        Arc::new(WorkerEntry {
            compiled: match EntryBootstrap::new() {
                Ok(compiled) => Some(compiled),
                Err(error) => {
                    self.metrics
                        .entry_cache_error
                        .get_or_init(|| ("create", error.kind()));
                    None
                }
            },
            launcher: self.launcher(),
            bootstrap: bootstrap.into(),
            source: source.into(),
            argv: argv.to_vec(),
        })
    }

    /// The replacement gets only the operator-selected entry and an
    /// application environment. Never interpret guest strings as host flags.
    pub(crate) fn exec_environment(
        &self,
        argv: &[String],
        request: &Value,
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        let args = request[1].as_array().ok_or("EINVAL: exec arguments")?;
        if argv.is_empty()
            || request[0] != "/cavetto"
            || args.first().and_then(Value::as_str) != Some("/cavetto")
            || args.len() != argv.len() + 1
            || args[1..]
                .iter()
                .zip(argv)
                .any(|(a, b)| a.as_str() != Some(b.as_str()))
            || !self
                .permissions
                .evaluate(&self.ctx, PROCESS_CAPABILITY, None, None, false)
                .allowed
        {
            return Err("EACCES: process replacement not granted".into());
        }
        let mut env = std::collections::BTreeMap::new();
        for entry in request[2].as_array().ok_or("EINVAL: exec environment")? {
            let (key, value) = entry
                .as_str()
                .filter(|s| !s.contains('\0'))
                .and_then(|s| s.split_once('='))
                .ok_or("EINVAL: exec environment entry")?;
            env.insert(key.to_owned(), value.to_owned());
        }
        Ok(env)
    }

    pub(crate) fn spawn_command(
        &mut self,
        path: &Path,
        args: &[String],
        timeout: u64,
        limit: usize,
        synchronous: bool,
    ) -> io::Result<Value> {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        if !self
            .permissions
            .evaluate(&self.ctx, PROCESS_CAPABILITY, None, None, false)
            .allowed
            || !path.is_absolute()
        {
            return Err(denied());
        }
        // Only root-owned installations are eligible. Reject setid
        // programs and directories that can be replaced by ordinary users.
        let path = path.canonicalize()?;
        if !path.is_file() {
            return Err(denied());
        }
        for entry in path.ancestors() {
            let meta = entry.metadata()?;
            if meta.uid() != 0 || meta.mode() & 0o6022 != 0 {
                return Err(denied());
            }
        }
        // Never allow executable text files to trigger the Unix shell fallback.
        use std::io::Read;
        let mut magic = [0; 4];
        std::fs::File::open(&path)?.read_exact(&mut magic)?;
        if magic != *b"\x7fELF" {
            return Err(denied());
        }
        let mut command = Command::new(&path);
        command.args(args);
        let pending = self.launcher().start(command, None, timeout, limit, None)?;
        self.dispatch(pending, synchronous, None)
    }

    /// Re-enter this already running host, never an app-provided executable.
    /// The fresh generation has no child command or network grant. Stage
    /// stdout in a regular file so fsync works, then deliver bounded output
    /// only after checking the parent's generation handle.
    pub(crate) fn spawn_entry(
        &mut self,
        bootstrap: &str,
        source: &str,
        argv: &[String],
        worker: Option<&WorkerEntry>,
        request: &Value,
        synchronous: bool,
    ) -> io::Result<Value> {
        let pending = self
            .launcher()
            .start_entry(
                LaunchSource {
                    bootstrap,
                    source,
                    argv,
                    compiled: worker.and_then(|worker| worker.compiled.as_ref()),
                },
                request,
                None,
            )?;
        self.dispatch(pending, synchronous, None)
    }

    pub(super) fn child_active(&self, id: u64) -> bool {
        self.children
            .get(&id)
            .is_some_and(|child| self.permissions.is_handle_active(&child.handle))
    }

    pub(crate) fn spawn_cluster(
        &mut self,
        bootstrap: &str,
        source: &str,
        argv: &[String],
        request: &Value,
        role: ClusterRole,
        listener: Option<Arc<tokio::net::TcpListener>>,
    ) -> io::Result<Value> {
        // A supervisor may launch one primary, and that primary one worker
        // at a time. No terminal worker receives a further launch grant.
        if !matches!(role, ClusterRole::Worker { .. }) && !self.children.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let worker = match role {
            ClusterRole::Primary => 0,
            _ => request[4]
                .as_u64()
                .filter(|n| (1..=u32::MAX as u64).contains(n))
                .ok_or(io::ErrorKind::InvalidInput)?,
        };
        let (local, peer) = super::ipc::pair()?;
        let id = self.next;
        let (channel, reader) =
            super::ipc::Channel::start(local, id, self.emitter.clone(), &self.runtime)?;
        if let Some(listener) =
            listener.filter(|_| matches!(role, ClusterRole::Worker { listen: true }))
        {
            channel
                .send(&json!(["peer"]), Some(&listener))
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
                .inspect_err(|_| self.next += 1)?;
        }
        // A failed launch can still enqueue EOF. Do not reuse its channel id.
        let pending = self
            .launcher()
            .start_entry(
                LaunchSource { bootstrap, source, argv, compiled: None },
                request,
                Some((worker, peer, role)),
            )
            .inspect_err(|_| self.next += 1)?;
        self.channels.insert(id, channel);
        self.dispatch(pending, false, Some(reader))
    }

    pub(crate) fn cluster_child(&mut self, fd: &std::os::fd::OwnedFd) -> Result<(), String> {
        if !self.channels.contains_key(&0) {
            let (channel, _reader) = super::ipc::Channel::start(
                fd.try_clone().map_err(|e| e.to_string())?,
                0,
                self.emitter.clone(),
                &self.runtime,
            )
            .map_err(|e| e.to_string())?;
            self.channels.insert(0, channel);
        }
        Ok(())
    }

    pub(crate) fn primary_ref(&mut self, active: bool) {
        if let Some(reference) = self
            .channels
            .get_mut(&0)
            .and_then(|channel| channel.reference.as_mut())
        {
            reference.set(active);
        }
    }

    pub(crate) fn cluster_op(
        &mut self,
        id: u64,
        close: bool,
        packet: &Value,
        listener: Option<Arc<tokio::net::TcpListener>>,
    ) -> Result<Value, String> {
        if close {
            self.channels.remove(&id);
            return Ok(Value::Null);
        }
        if id != 0 && !self.child_active(id) {
            return Err("EACCES: child is no longer active".into());
        }
        let channel = self.channels.get(&id).ok_or("EPIPE: IPC channel closed")?;
        channel.send(packet, listener.as_deref()).map(Value::Bool)
    }

    fn dispatch(
        &mut self,
        pending: Pending,
        synchronous: bool,
        reader: Option<tokio::task::JoinHandle<()>>,
    ) -> io::Result<Value> {
        if synchronous {
            return Ok(self.launcher().wait(pending));
        }
        let Pending { running, pid, work } = pending;
        let id = self.next;
        self.next += 1;
        self.children.insert(id, running);
        let emitter = self.emitter.clone();
        self.runtime.spawn(async move {
            let result = work.await;
            // Deliver all packets queued before EOF ahead of process exit.
            if let Some(reader) = reader {
                let _ = reader.await;
            }
            emitter.send(Event::Child(id, result));
        });
        Ok(json!({"id":id,"pid":pid}))
    }
}

/// One JS turn may invoke more than one synchronous child. Only time spent
/// waiting for an approved command counts here. Never extend the turn by more
/// than one native command timeout, even if JS starts children in a loop.
#[derive(Default)]
pub(crate) struct CommandWait(std::sync::Mutex<(Duration, Option<std::time::Instant>)>);

impl CommandWait {
    pub(crate) fn reset(&self) {
        if let Ok(mut time) = self.0.lock() {
            *time = Default::default();
        }
    }
    pub(crate) fn elapsed(&self) -> Duration {
        let Ok(time) = self.0.lock() else {
            return Duration::ZERO;
        };
        let active = time.1.map(|start| start.elapsed()).unwrap_or_default();
        (time.0 + active).min(Duration::from_millis(MAX_MS))
    }
    fn measure(&self, work: impl FnOnce() -> Value) -> Value {
        let start = std::time::Instant::now();
        if let Ok(mut time) = self.0.lock() {
            time.1 = Some(start);
        }
        let result = work();
        if let Ok(mut time) = self.0.lock() {
            time.0 += start.elapsed();
            time.1 = None;
        }
        result
    }
}

impl WorkerEntry {
    pub(crate) fn bootstrap_cache(&self) -> Option<Arc<crate::stencil::StencilCache>> {
        self.compiled.as_ref().map(|entry| entry.cache.clone())
    }

    pub(crate) fn spawn_sync(&self, request: &Value, wait: &CommandWait) -> Value {
        match self
            .launcher
            .start_entry(
                LaunchSource {
                    bootstrap: &self.bootstrap,
                    source: &self.source,
                    argv: &self.argv,
                    compiled: self.compiled.as_ref(),
                },
                request,
                None,
            )
        {
            Ok(pending) => wait.measure(|| self.launcher.wait(pending)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => json!({"error":"EAGAIN"}),
            Err(_) => json!({"error":"EACCES"}),
        }
    }
}

impl Launcher {
    fn start_entry(
        &self,
        entry: LaunchSource<'_>,
        request: &Value,
        ipc: Option<(u64, std::os::fd::OwnedFd, ClusterRole)>,
    ) -> io::Result<Pending> {
        if entry.argv.is_empty()
            || json!(entry.argv) != request[0]
            || !self
                .permissions
                .evaluate(&self.ctx, PROCESS_CAPABILITY, None, None, false)
                .allowed
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let timeout = request[1].as_u64().unwrap_or(MAX_MS);
        let limit = request[2]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(MAX_PIPE);
        let env = &request[3];
        if !env.is_null()
            && !env
                .as_object()
                .is_some_and(|values| values.values().all(Value::is_string))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.start(
            Command::new("/proc/self/exe"),
            Some((entry, env)),
            timeout,
            limit,
            ipc,
        )
    }

    fn start(
        &self,
        mut command: Command,
        entry: Option<(LaunchSource<'_>, &Value)>,
        timeout: u64,
        limit: usize,
        ipc: Option<(u64, std::os::fd::OwnedFd, ClusterRole)>,
    ) -> io::Result<Pending> {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let inherited_group = matches!(ipc, Some((_, _, ClusterRole::NestedWorker)));
        let mut builder = tempfile::Builder::new();
        builder.prefix("cavetto-command-").permissions(std::fs::Permissions::from_mode(0o700));
        // The supervisor owns the primary's private cwd and recursively
        // removes it even if the entire group is killed before destructors run.
        let directory = if inherited_group {
            builder.tempdir_in(std::env::current_dir()?)?
        } else {
            builder.tempdir()?
        };
        command.env_clear();
        let stdout_file = if let Some((entry, env)) = entry {
            // This is application data. Do not install it in the native process
            // environment or expose it on the command line.
            if !env.is_null() {
                std::fs::write(
                    directory.path().join("environment.json"),
                    serde_json::to_vec(env)?,
                )?;
            }
            std::fs::write(directory.path().join("bootstrap.js"), entry.bootstrap)?;
            std::fs::write(directory.path().join("entry.js"), entry.source)?;
            if let Some(compiled) = entry.compiled {
                // Linking is optional. The child always receives and checks the source.
                if let Err(error) = compiled
                    .cache
                    .stage_entry_bootstrap(&directory.path().join("state"))
                {
                    self.metrics
                        .entry_cache_error
                        .get_or_init(|| ("stage", error.kind()));
                }
            }
            let out = tempfile::tempfile()?;
            command
                .args(["bootstrap.js", "entry.js", "state", "--node-compat-child"])
                .arg(serde_json::to_string(&entry.argv)?)
                .stdout(Stdio::from(out.try_clone()?));
            Some(out)
        } else {
            command.stdout(Stdio::piped());
            None
        };
        // Keep a nested worker in the primary's group so revoking the
        // outer grant or hitting its timeout stops both processes.
        if !inherited_group {
            command.process_group(0);
        }
        if let Some((worker, fd, role)) = ipc {
            if matches!(role, ClusterRole::Worker { listen: true }) {
                // Only an explicit operator grant enables a loopback ephemeral
                // listener. Guest environment variables stay in environment.json.
                command.env("BENCH_OFFICIAL_LISTEN", "1");
            }
            command.arg(worker.to_string()).stdin(Stdio::from(fd));
        } else {
            command.stdin(Stdio::null());
        }
        let (signal, rx) = watch::channel(None);
        let (signals, commands) = mpsc::channel(8);
        let handle = self
            .permissions
            .register_session_handle(
                PROCESS_CAPABILITY,
                &self.ctx.generation_id,
                "node.command",
                Arc::new(move || {
                    signal.send_replace(Some("EACCES"));
                }),
            )
            .map_err(|_| denied())?;
        let _entered = self.runtime.enter();
        let child = command
            .current_dir(directory.path())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(e) => {
                self.permissions
                    .release_generation_handle(&handle, &self.ctx.generation_id);
                return Err(e);
            }
        };
        let pid = child.id();
        let running = Running {
            _permit: permit,
            handle,
            signals,
            reference: TaskReference::new(&self.metrics),
        };
        let group = Group {
            inherited_group,
            child,
            stdout_file,
            _directory: directory,
        };
        let work = run(
            group,
            commands,
            rx,
            Duration::from_millis(timeout.clamp(1, MAX_MS)),
            limit.min(MAX_PIPE),
        );
        Ok(Pending {
            running,
            pid,
            work: Box::pin(work),
        })
    }
    fn wait(&self, pending: Pending) -> Value {
        // The calling JS thread waits. Pipe draining and revocation run on
        // the reactor, independently of the parent's event loop.
        let Pending { running, work, .. } = pending;
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        self.runtime.spawn(async move { send.send(work.await) });
        let result = receive.recv().unwrap_or_else(|_| json!({"error":"EIO"}));
        running.finish(self, result)
    }
}

impl NodeIo {
    pub(crate) fn reference_command(&mut self, id: u64, active: bool) {
        if let Some(child) = self.children.get_mut(&id) {
            child.reference.set(active);
        }
    }

    pub(crate) fn kill_command(&self, id: u64, requested: &str) -> bool {
        let signal = match requested {
            "SIGTERM" => Signal::TERM,
            "SIGKILL" => Signal::KILL,
            "SIGINT" => Signal::INT,
            "SIGHUP" => Signal::HUP,
            _ => return false,
        };
        self.children
            .get(&id)
            .is_some_and(|child| child.signals.try_send(signal).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_bootstrap_verifies_the_private_handoff_without_sharing_app_cache() {
        let parent = EntryBootstrap::new().unwrap();
        let child = tempfile::tempdir().unwrap();
        let state = child.path().join("state");
        let app = crate::stencil::StencilCache::open(
            crate::stencil::dir_opt(&state),
            &crate::spidermonkey::version(),
        )
        .unwrap();
        let name = crate::stencil::NODE_BOOTSTRAP;
        app.write_atomic(name, "host", b"application").unwrap();
        let cache = app.entry_bootstrap();
        assert!(cache.read_verified(name, "host").unwrap().is_none());
        parent
            .cache
            .write_atomic(name, "host", b"compiled")
            .unwrap();
        parent.cache.stage_entry_bootstrap(&state).unwrap();
        assert_eq!(
            cache.read_verified(name, "host").unwrap().unwrap(),
            b"compiled"
        );
        assert!(cache.read_verified(name, "changed").is_err());
        assert!(cache.read_verified(name, "host").unwrap().is_none());
        parent.cache.stage_entry_bootstrap(&state).unwrap();
        drop(parent);
        assert_eq!(
            cache.read_verified(name, "host").unwrap().unwrap(),
            b"compiled"
        );
        assert_eq!(
            app.read_verified(name, "host").unwrap().unwrap(),
            b"application"
        );
    }

    #[test]
    fn command_wait_only_counts_native_time_in_the_current_turn() {
        let wait = CommandWait::default();
        assert_eq!(wait.elapsed(), Duration::ZERO);
        // Simulate a child that has not yet replied when the turn timer fires.
        if let Ok(mut time) = wait.0.lock() {
            time.1 = Some(std::time::Instant::now() - Duration::from_millis(10));
        }
        assert!(wait.elapsed() >= Duration::from_millis(10));
        wait.reset();
        assert_eq!(wait.elapsed(), Duration::ZERO);
        if let Ok(mut time) = wait.0.lock() {
            time.0 = Duration::from_millis(MAX_MS + 1);
        }
        assert_eq!(wait.elapsed(), Duration::from_millis(MAX_MS));
        wait.reset();
        assert_eq!(wait.elapsed(), Duration::ZERO);
    }
}
