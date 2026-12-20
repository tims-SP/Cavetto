//! Linux-only execution of a trusted, non-daemonizing host command.
//! The application supplies a logical name and an exact argv match, never
//! an executable path, input stream, working directory or environment.
use super::{Event, NodeIo, TaskReference, PROCESS_CAPABILITY};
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

const MAX_CHILDREN: usize = 4;
const MAX_PIPE: usize = 256 * 1024;
const MAX_MS: u64 = 5000;

pub(super) struct Running {
    reference: TaskReference,
    handle: String,
    signals: mpsc::Sender<Signal>,
}

impl Running {
    pub(super) fn finish(self, io: &NodeIo, result: Value) -> Value {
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

struct Group {
    child: Child,
    stdout_file: Option<std::fs::File>,
    _directory: tempfile::TempDir,
}
impl Group {
    fn stop(&mut self) -> io::Result<()> {
        // id() becomes None after reaping. Never signal a reusable process id.
        if let Some(pid) = self.child.id().and_then(|id| Pid::from_raw(id as i32)) {
            if kill_process_group(pid, Signal::KILL).is_err() {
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

async fn read(mut pipe: impl AsyncRead + Unpin, limit: usize) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    (&mut pipe)
        .take((limit + 1) as u64)
        .read_to_end(&mut output)
        .await?;
    if output.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(output)
}

async fn run(
    mut group: Group,
    mut signals: mpsc::Receiver<Signal>,
    mut cancel: watch::Receiver<Option<&'static str>>,
    timeout: Duration,
    limit: usize,
) -> Value {
    let pid = group.child.id();
    let work = async {
        let stdout = group.child.stdout.take();
        let stderr = group.child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let (out, err) = tokio::try_join!(
            async {
                match stdout {
                    Some(pipe) => read(pipe, limit).await,
                    None => Ok(Vec::new()),
                }
            },
            read(stderr, limit)
        )?;
        let status = group.child.wait().await?;
        let out = if let Some(mut file) = group.stdout_file.take() {
            use std::io::{Read, Seek};
            file.rewind()?;
            let mut bytes = Vec::new();
            file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
            if bytes.len() > limit {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            bytes
        } else {
            out
        };
        Ok::<_, io::Error>(
            json!({"code":status.code(), "signal":status.signal(), "stdout":STANDARD.encode(out), "stderr":STANDARD.encode(err)}),
        )
    };
    let result = {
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
                        if let Err(error) = kill_process_group(group_id, signal) {
                            if error != rustix::io::Errno::SRCH { break Err("EIO"); }
                        }
                    }
                }
                result = &mut work => break result.map_err(|e| if e.kind()==io::ErrorKind::FileTooLarge {
                    "ERR_CHILD_PROCESS_STDIO_MAXBUFFER"
                } else { "EIO" }),
            }
        }
    };
    let mut result = match result {
        Ok(value) => value,
        Err(reason) => {
            if group.stop().is_err() || group.child.wait().await.is_err() {
                json!({"error":"EIO"})
            } else {
                json!({"error":reason})
            }
        }
    };
    drop(group);
    result["pid"] = json!(pid);
    result
}

impl NodeIo {
    pub(crate) fn spawn_command(
        &mut self,
        path: &Path,
        args: &[String],
        timeout: u64,
        limit: usize,
        synchronous: bool,
    ) -> io::Result<Value> {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        if self.children.len() >= MAX_CHILDREN {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if !self
            .permissions
            .evaluate(&self.ctx, PROCESS_CAPABILITY, None, None, false)
            .allowed
            || !path.is_absolute()
            || !path.is_file()
        {
            return Err(denied());
        }
        // Only root-owned installations are eligible. Reject setid
        // programs and directories that can be replaced by ordinary users.
        let path = path.canonicalize()?;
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
        self.launch(command, None, timeout, limit, synchronous)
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
        timeout: u64,
        limit: usize,
        synchronous: bool,
    ) -> io::Result<Value> {
        if self.children.len() >= MAX_CHILDREN
            || !self
                .permissions
                .evaluate(&self.ctx, PROCESS_CAPABILITY, None, None, false)
                .allowed
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let command = Command::new("/proc/self/exe");
        self.launch(
            command,
            Some((bootstrap, source, argv)),
            timeout,
            limit,
            synchronous,
        )
    }

    fn launch(
        &mut self,
        mut command: Command,
        entry: Option<(&str, &str, &[String])>,
        timeout: u64,
        limit: usize,
        synchronous: bool,
    ) -> io::Result<Value> {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let directory = tempfile::Builder::new()
            .prefix("cavetto-command-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        command.env_clear();
        let stdout_file = if let Some((bootstrap, source, argv)) = entry {
            std::fs::write(directory.path().join("bootstrap.js"), bootstrap)?;
            std::fs::write(directory.path().join("entry.js"), source)?;
            let out = tempfile::tempfile()?;
            command
                .args(["bootstrap.js", "entry.js", "state", "--node-compat-child"])
                .arg(serde_json::to_string(argv)?)
                .stdout(Stdio::from(out.try_clone()?));
            Some(out)
        } else {
            command.stdout(Stdio::piped());
            None
        };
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
            .process_group(0)
            .stdin(Stdio::null())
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
            handle,
            signals,
            reference: TaskReference::new(&self.metrics),
        };
        let group = Group {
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
        if synchronous {
            // Only the application thread waits. The reactor owns two worker
            // threads, so cancellation and draining both pipes remain live.
            // Do not drain or reorder unrelated events during a sync call.
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            self.runtime.spawn(async move { send.send(work.await) });
            let result = receive.recv().unwrap_or_else(|_| json!({"error":"EIO"}));
            return Ok(running.finish(self, result));
        }
        let id = self.next;
        self.next += 1;
        self.children.insert(id, running);
        let emitter = self.emitter.clone();
        self.runtime.spawn(async move {
            emitter.send(Event::Child(id, work.await));
        });
        Ok(json!({"id":id,"pid":pid}))
    }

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
