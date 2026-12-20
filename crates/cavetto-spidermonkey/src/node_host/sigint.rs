//! Dedicated Linux SIGINT transport. See docs/specs/node-compat.md.
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use nix::sys::signal::Signal;
use nix::sys::signal::{raise, SigSet};
use nix::sys::signalfd::{SfdFlags, SignalFd};

const ENABLED: u8 = 0b01;
const LISTENING: u8 = 0b10;

pub(super) struct Watcher {
    flags: Arc<AtomicU8>,
    pending: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    control: UnixStream,
}

impl Watcher {
    pub(super) fn start(
        wake: Arc<super::Wake>,
        capture: impl Fn() -> Option<String> + Send + 'static,
    ) -> Result<Self, String> {
        let mask = SigSet::thread_get_mask()
            .map_err(|e| format!("failed to read thread signal mask: {e}"))?;
        if !mask.contains(Signal::SIGINT) {
            return Err("SIGINT must be blocked before starting signal watcher".to_string());
        }

        let mut sig_mask = SigSet::empty();
        sig_mask.add(Signal::SIGINT);

        let signal_fd =
            SignalFd::with_flags(&sig_mask, SfdFlags::SFD_CLOEXEC | SfdFlags::SFD_NONBLOCK)
                .map_err(|e| format!("failed to create signalfd: {e}"))?;

        let (control_read, control_write) =
            UnixStream::pair().map_err(|e| format!("failed to create control socket: {e}"))?;
        let flags = Arc::new(AtomicU8::new(0));
        let pending = Arc::new(AtomicBool::new(false));

        let thread_flags = Arc::clone(&flags);
        let thread_pending = Arc::clone(&pending);

        let handle = thread::Builder::new()
            .name("sigint-watcher".to_string())
            .spawn(move || {
                run(
                    signal_fd,
                    control_read,
                    thread_flags,
                    thread_pending,
                    wake,
                    capture,
                );
            })
            .map_err(|e| format!("failed to spawn signal watcher thread: {e}"))?;

        Ok(Self {
            flags,
            pending,
            thread: Some(handle),
            control: control_write,
        })
    }

    pub(super) fn configure(&self, trace: bool, listening: bool) {
        let mut next = 0u8;
        if trace {
            next |= ENABLED;
        }
        if listening {
            next |= LISTENING;
        }
        self.flags.store(next, Ordering::SeqCst);
    }

    pub(super) fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::SeqCst)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.control.shutdown(std::net::Shutdown::Write);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn run(
    signal_fd: SignalFd,
    control: UnixStream,
    flags: Arc<AtomicU8>,
    pending: Arc<AtomicBool>,
    wake: Arc<super::Wake>,
    capture: impl Fn() -> Option<String>,
) {
    use nix::errno::Errno;
    use std::os::fd::AsFd;

    loop {
        let mut fds = [
            PollFd::new(signal_fd.as_fd(), PollFlags::POLLIN),
            PollFd::new(control.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut fds, PollTimeout::NONE) {
            Ok(_) => {}
            Err(Errno::EINTR) => continue,
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "signal watcher poll failed: {e}");
                return;
            }
        }

        if fds[1].any() != Some(false) {
            return;
        }

        match signal_fd.read_signal() {
            Ok(Some(_)) => {}
            Ok(None) => continue,
            Err(Errno::EINTR) => continue,
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "signal watcher read failed: {e}");
                return;
            }
        }

        let current = flags.load(Ordering::Acquire);

        if current & LISTENING != 0 {
            pending.store(true, Ordering::Release);
            wake.notify();
            continue;
        }

        if current & ENABLED != 0 {
            let stack = capture().unwrap_or_default();
            let _ = writeln!(
                std::io::stderr(),
                "KEYBOARD_INTERRUPT: Script execution was interrupted by `SIGINT`{stack}"
            );
        }
        // Only this dedicated Linux process opted into OS signal semantics.
        // Re-raise on an unblocked thread to preserve the parent's wait status.
        let mut mask = SigSet::empty();
        mask.add(Signal::SIGINT);
        if mask.thread_unblock().is_ok() {
            let _ = raise(Signal::SIGINT);
        }
        process::exit(130);
    }
}
