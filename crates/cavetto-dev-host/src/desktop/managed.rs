//! Process-owned retirement for installed, signed desktop apps.
use super::app_command;
use crate::SignedLaunch;
use cavetto_core::{app::InstalledApp, tasks::TaskId, Subject};
use std::{
    io,
    path::Path,
    process::{Child, ExitStatus},
    sync::Arc,
};
#[cfg(unix)]
use std::{
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixDatagram,
    },
    process::{Command, Stdio},
};

#[cfg(all(unix, feature = "spidermonkey"))]
mod continuation;
#[cfg(all(unix, feature = "spidermonkey"))]
pub use continuation::SignedTaskPair;
#[cfg(all(unix, feature = "bundled-desktop"))]
mod mounted;
#[cfg(all(unix, feature = "bundled-desktop"))]
mod registration;
#[cfg(unix)]
mod task_binding;

#[cfg(unix)]
const RECEIPT_CHANNEL: &str = "CAVETTO_MANAGED_LAUNCH_RECEIPT";
#[cfg(unix)]
const MAX_RECEIPT_BYTES: usize = 1024;

#[derive(PartialEq, Eq)]
#[cfg_attr(unix, derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(unix, serde(deny_unknown_fields))]
struct LaunchIdentity {
    app: String,
    installation: String,
    version: u64,
    publisher: String,
    digest: String,
    generation: String,
}

impl LaunchIdentity {
    #[cfg(unix)]
    fn from_signed_launch(launch: &SignedLaunch) -> Self {
        let subject = launch.subject();
        Self {
            app: subject.app().to_owned(),
            installation: subject.installation().to_owned(),
            version: subject.version(),
            publisher: launch.publisher().to_owned(),
            digest: launch.archive_digest().to_owned(),
            generation: subject.generation().to_owned(),
        }
    }

    fn matches_live_installation(&self, subject: &Subject) -> bool {
        subject.is_live()
            && subject.app() == self.app
            && subject.installation() == self.installation
            && subject.version() == self.version
    }

    fn is_predecessor(&self, current: &Subject) -> bool {
        current.generation() != self.generation
            && self.matches_live_installation(current)
            && current.matches_signed_release(&self.publisher, &self.digest)
    }

    fn matches_live_subject(&self, subject: &Subject) -> bool {
        self.generation == subject.generation() && self.matches_live_installation(subject)
    }
}

/// Process-local identity of a managed launch from its inherited endpoint.
/// The trusted registration owner may retain it without granting authority.
#[derive(Clone)]
pub struct ManagedLaunch {
    primary: Arc<LaunchIdentity>,
    #[cfg(all(unix, feature = "spidermonkey"))]
    provider: Option<Arc<LaunchIdentity>>,
}

#[cfg(unix)]
enum LaunchReceipt {
    Single(LaunchIdentity),
    #[cfg(feature = "spidermonkey")]
    Pair([LaunchIdentity; 2]),
}

#[cfg(unix)]
impl LaunchReceipt {
    fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes.first()? {
            b'{' => serde_json::from_slice(bytes).ok().map(Self::Single),
            #[cfg(feature = "spidermonkey")]
            b'[' => serde_json::from_slice(bytes).ok().map(Self::Pair),
            _ => None,
        }
    }

    fn register(self, app: &str, digest: &str) -> Option<ManagedLaunch> {
        let launch = match self {
            Self::Single(primary) => ManagedLaunch {
                primary: Arc::new(primary),
                #[cfg(feature = "spidermonkey")]
                provider: None,
            },
            #[cfg(feature = "spidermonkey")]
            Self::Pair([primary, provider]) => {
                if primary.app == provider.app || primary.generation == provider.generation {
                    return None;
                }
                ManagedLaunch {
                    primary: Arc::new(primary),
                    provider: Some(Arc::new(provider)),
                }
            }
        };
        (launch.primary.app == app && launch.primary.digest == digest).then_some(launch)
    }
}

impl ManagedLaunch {
    pub fn same_launch(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.primary, &other.primary)
    }
}

/// Evidence retained by the manager that its particular signed child exited.
pub struct RetiredLaunch(ManagedLaunch);

impl RetiredLaunch {
    pub fn retired_launch(&self, launch: &ManagedLaunch) -> bool {
        self.0.same_launch(launch)
    }

    /// Match the original fenced generation to the same release in a live launch.
    /// Core separately checks the original approval and task checkpoint.
    pub fn fences(&self, original_generation: &str, successor: &SignedLaunch) -> bool {
        self.0.primary.generation == original_generation
            && self.0.primary.is_predecessor(successor.subject())
    }

    /// Resolve both predecessor generations from one observed child exit.
    /// Only the trusted native workspace can use these for a result recheck.
    #[cfg(all(unix, feature = "spidermonkey"))]
    pub fn save_predecessors(&self, caller: &Subject, provider: &Subject) -> Option<[String; 2]> {
        let original = &self.0.primary;
        let peer = self.0.provider.as_ref()?;
        (original.is_predecessor(caller) && peer.is_predecessor(provider))
            .then(|| [original.generation.clone(), peer.generation.clone()])
    }
}

pub struct ManagedAppExit {
    pub status: ExitStatus,
    pub retired: Option<RetiredLaunch>,
}

/// The launch receipt and process handle always belong to the same spawn.
pub struct ManagedApp {
    child: Child,
    #[cfg(unix)]
    receipt: Option<UnixDatagram>,
    #[cfg(unix)]
    app: String,
    #[cfg(unix)]
    digest: String,
    binding: Option<ManagedLaunch>,
    #[cfg(unix)]
    task_binding: task_binding::TaskBinding,
}

impl ManagedApp {
    /// Track a child without a private launch channel. Its exit releases
    /// the manager's busy state but can never prove a signed VM retired.
    pub fn unbound(child: Child) -> Self {
        Self {
            child,
            #[cfg(unix)]
            receipt: None,
            #[cfg(unix)]
            app: String::new(),
            #[cfg(unix)]
            digest: String::new(),
            binding: None,
            #[cfg(unix)]
            task_binding: task_binding::TaskBinding::default(),
        }
    }

    /// Start the same installed-app entry as the ordinary desktop launcher.
    ///
    /// # Errors
    /// Returns an error if the application process cannot start.
    pub fn open(root: &Path, app: &str, digest: &str) -> io::Result<Self> {
        let mut command = app_command(root, app, digest)?;
        #[cfg(unix)]
        {
            Self::spawn(&mut command, app, digest)
        }
        #[cfg(not(unix))]
        {
            command.spawn().map(Self::unbound)
        }
    }

    #[cfg(unix)]
    fn spawn(command: &mut Command, app: &str, digest: &str) -> io::Result<Self> {
        let channel = UnixDatagram::pair().and_then(|(reader, writer)| {
            reader.set_nonblocking(true)?;
            writer.set_nonblocking(true)?;
            Ok((reader, writer))
        });
        let (child, receipt) = match channel {
            Ok((reader, writer)) => {
                let writer: OwnedFd = writer.into();
                let child = command
                    .stdin(Stdio::from(writer))
                    .env(RECEIPT_CHANNEL, "1")
                    .spawn();
                // Command retains its input handle after spawning.
                command.stdin(Stdio::null()).env_remove(RECEIPT_CHANNEL);
                (child?, Some(reader))
            }
            Err(_) => return command.env_remove(RECEIPT_CHANNEL).spawn().map(Self::unbound),
        };
        Ok(Self {
            child,
            receipt,
            app: app.to_owned(),
            digest: digest.to_owned(),
            binding: None,
            task_binding: task_binding::TaskBinding::default(),
        })
    }

    #[cfg(unix)]
    fn receive_binding(&mut self) {
        if self.binding.is_some() {
            return;
        }
        let Some(receipt) = &self.receipt else {
            return;
        };
        let mut bytes = [0; MAX_RECEIPT_BYTES + 1];
        #[cfg(target_os = "macos")]
        let mut saw_reset = false;
        let result = loop {
            match receipt.recv(&mut bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                // Darwin can report a pending ECONNRESET on peer close. Drain
                // once more: only complete datagrams are evidence, and only
                // Child::wait can attest retirement.
                #[cfg(target_os = "macos")]
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset && !saw_reset => {
                    saw_reset = true;
                }
                Err(error) if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => return,
                received => break received,
            }
        };
        // Only the endpoint of this spawn can supply its launch receipt.
        self.binding = result
            .ok()
            .filter(|size| *size <= MAX_RECEIPT_BYTES)
            .and_then(|size| LaunchReceipt::decode(&bytes[..size]))
            .and_then(|receipt| receipt.register(&self.app, &self.digest));
        if self.binding.is_none() {
            self.receipt = None;
        }
    }

    /// The host's registration handle for this still-running child.
    pub fn live_launch(&mut self) -> io::Result<Option<ManagedLaunch>> {
        #[cfg(unix)]
        self.receive_binding();
        if self.child.try_wait()?.is_some() {
            return Ok(None);
        }
        Ok(self.binding.clone())
    }

    /// Start one private proof round for an original task. The trusted owner
    /// must resolve the exact launch and task's explicit current approval.
    #[cfg(unix)]
    pub fn begin_task_binding(
        &mut self,
        task: &TaskId,
        current_approval: impl FnOnce(&ManagedLaunch, &TaskId) -> Option<[u8; 32]>,
    ) -> io::Result<()> {
        let launch = self.live_launch()?.ok_or_else(task_binding::denied)?;
        let approval = current_approval(&launch, task).ok_or_else(task_binding::denied)?;
        let socket = self.receipt.as_ref().ok_or_else(task_binding::denied)?;
        self.task_binding.begin(socket, task, approval)
    }

    /// Take a matching proof once, after rechecking the live child and the
    /// same explicit approval. The caller must serialize use with revocation.
    /// The proof never accepts or executes the task.
    #[cfg(unix)]
    pub fn poll_task_binding(
        &mut self,
        task: &TaskId,
        current_approval: impl FnOnce(&ManagedLaunch, &TaskId) -> Option<[u8; 32]>,
    ) -> io::Result<Option<()>> {
        let launch = self.live_launch()?.ok_or_else(task_binding::denied)?;
        let socket = self.receipt.as_ref().ok_or_else(task_binding::denied)?;
        let Some(reply) = self.task_binding.poll(socket, task)? else {
            return Ok(None);
        };
        if !reply.matches_approval(current_approval(&launch, task))
            || self.child.try_wait()?.is_some()
        {
            return Err(task_binding::denied());
        }
        Ok(Some(()))
    }

    /// Check the exact subject against this launch's signed receipt and live child.
    ///
    /// Use an authenticated Core subject at the confirmation boundary. This
    /// checks the current launch only. The approval owner still decides consent.
    ///
    /// # Errors
    /// Denies an absent receipt, a mismatched subject or a child that has exited.
    /// Propagates errors from observing the child.
    pub fn require_live_subject(&mut self, subject: &Subject) -> io::Result<()> {
        if self
            .live_binding()?
            .is_some_and(|binding| binding.matches_live_subject(subject))
        {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no live signed launch for this subject",
        ))
    }

    fn live_binding(&mut self) -> io::Result<Option<&LaunchIdentity>> {
        #[cfg(unix)]
        self.receive_binding();
        if self.child.try_wait()?.is_some() {
            return Ok(None);
        }
        Ok(self.binding.as_ref().map(|launch| launch.primary.as_ref()))
    }

    /// Check the owned process without waiting. A live or unobservable process
    /// cannot yield retirement evidence.
    ///
    /// # Errors
    /// Returns errors from observing the child process.
    pub fn poll_exit(&mut self) -> io::Result<Option<ManagedAppExit>> {
        #[cfg(unix)]
        self.receive_binding();
        let Some(status) = self.child.try_wait()? else {
            return Ok(None);
        };
        // The child may have published between the first poll and its exit.
        #[cfg(unix)]
        self.receive_binding();
        #[cfg(unix)]
        {
            self.receipt = None;
            self.task_binding = task_binding::TaskBinding::default();
        }
        Ok(Some(ManagedAppExit {
            status,
            retired: self.binding.take().map(RetiredLaunch),
        }))
    }
}

/// Publish the live identity only over the inherited manager endpoint.
/// Standalone opens have no endpoint and send nothing.
pub fn report_signed_launch(launch: &SignedLaunch) {
    #[cfg(unix)]
    if let Some(socket) = inherited_endpoint(launch) {
        let _ = send_launch(&socket, launch);
    }
    #[cfg(not(unix))]
    let _ = launch;
}

/// Publish the launch and answer private task proofs for the exact live lease.
/// A first-frame trial retains the ordinary launch receipt only.
pub fn serve_signed_launch(launch: &SignedLaunch, app: &Arc<InstalledApp>) {
    #[cfg(unix)]
    {
        let subject = launch.subject();
        if !app.owns_launch_subject(subject) {
            return;
        }
        let Some(socket) = inherited_endpoint(launch) else {
            return;
        };
        if send_launch(&socket, launch).is_err() || app.needs_confirmation {
            return;
        }
        let app = Arc::downgrade(app);
        let subject = subject.clone();
        let _ = std::thread::Builder::new()
            .name("managed-task-binding".into())
            .spawn(move || {
                let _ = task_binding::serve(socket, || {
                    app.upgrade()
                        .is_some_and(|app| app.owns_launch_subject(&subject))
                });
            });
    }
    #[cfg(not(unix))]
    let _ = (launch, app);
}

#[cfg(unix)]
fn inherited_endpoint(launch: &SignedLaunch) -> Option<UnixDatagram> {
    if !launch.subject().is_live() {
        return None;
    }
    manager_channel()
}

#[cfg(unix)]
fn manager_channel() -> Option<UnixDatagram> {
    if !std::env::var_os(RECEIPT_CHANNEL).is_some_and(|value| value == "1") {
        return None;
    }
    io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .ok()
        .map(UnixDatagram::from)
}

#[cfg(all(unix, feature = "spidermonkey"))]
fn send_pair(socket: &UnixDatagram, pair: &[LaunchIdentity; 2]) -> io::Result<()> {
    let message = serde_json::to_vec(pair).map_err(io::Error::other)?;
    if message.len() > MAX_RECEIPT_BYTES || socket.send(&message)? != message.len() {
        return Err(task_binding::denied());
    }
    Ok(())
}

#[cfg(unix)]
fn send_launch(socket: &UnixDatagram, launch: &SignedLaunch) -> io::Result<()> {
    let bytes = serde_json::to_vec(&LaunchIdentity::from_signed_launch(launch))
        .map_err(io::Error::other)?;
    if bytes.len() > MAX_RECEIPT_BYTES {
        return Err(task_binding::denied());
    }
    socket.send(&bytes)?;
    Ok(())
}

#[cfg(all(test, unix, feature = "spidermonkey"))]
mod tests;
