//! Process-owned retirement for installed, signed desktop apps.
use super::app_command;
use crate::SignedLaunch;
use cavetto_core::Subject;
#[cfg(unix)]
use std::{
    os::{fd::{AsFd, OwnedFd}, unix::net::UnixDatagram},
    process::{Command, Stdio},
};
use std::{
    io,
    path::Path,
    process::{Child, ExitStatus},
};

#[cfg(unix)]
const RECEIPT_CHANNEL: &str = "CAVETTO_MANAGED_LAUNCH_RECEIPT";
#[cfg(unix)]
const MAX_RECEIPT_BYTES: usize = 1024;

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

    fn matches_live_subject(&self, subject: &Subject) -> bool {
        self.generation == subject.generation() && self.matches_live_installation(subject)
    }
}

/// Evidence retained by the manager that its particular signed child exited.
pub struct RetiredLaunch(LaunchIdentity);

impl RetiredLaunch {
    /// Match the original fenced generation to the same release in a live launch.
    /// Core separately checks the original approval and task checkpoint.
    pub fn fences(&self, original_generation: &str, successor: &SignedLaunch) -> bool {
        let launch = &self.0;
        let current = successor.subject();
        launch.generation == original_generation
            && current.generation() != original_generation
            && launch.matches_live_installation(current)
            && successor.publisher() == launch.publisher
            && successor.archive_digest() == launch.digest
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
    binding: Option<LaunchIdentity>,
}

impl ManagedApp {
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
            Ok(Self {
                child: command.spawn()?,
                binding: None,
            })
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
            Err(_) => (command.env_remove(RECEIPT_CHANNEL).spawn()?, None),
        };
        Ok(Self {
            child,
            receipt,
            app: app.to_owned(),
            digest: digest.to_owned(),
            binding: None,
        })
    }

    #[cfg(unix)]
    fn receive_binding(&mut self) {
        let Some(receipt) = &self.receipt else {
            return;
        };
        let mut bytes = [0; MAX_RECEIPT_BYTES + 1];
        let result = receipt.recv(&mut bytes);
        if matches!(&result, Err(error) if error.kind() == io::ErrorKind::WouldBlock) {
            return;
        }
        // Read one datagram from the endpoint created for this child only.
        self.receipt = None;
        self.binding = result
            .ok()
            .filter(|size| *size <= MAX_RECEIPT_BYTES)
            .and_then(|size| serde_json::from_slice::<LaunchIdentity>(&bytes[..size]).ok())
            .filter(|launch| launch.app == self.app && launch.digest == self.digest);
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
        Ok(self.binding.as_ref())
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
    {
        let subject = launch.subject();
        if !subject.is_live()
            || !std::env::var_os(RECEIPT_CHANNEL).is_some_and(|value| value == "1")
        {
            return;
        }
        let Ok(writer) = io::stdin().as_fd().try_clone_to_owned() else {
            return;
        };
        let identity = LaunchIdentity::from_signed_launch(launch);
        if let Ok(bytes) = serde_json::to_vec(&identity) {
            if bytes.len() <= MAX_RECEIPT_BYTES {
                let _ = UnixDatagram::from(writer).send(&bytes);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = launch;
}

#[cfg(all(test, unix, feature = "spidermonkey"))]
mod tests;
