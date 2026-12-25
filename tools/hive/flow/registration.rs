//! Publish the latest observed pair on this launch's private channel.
//! A report alone never proves a save, an exit, or a right to retry a write.
use super::{send_pair, LaunchIdentity};
use std::{
    io,
    os::unix::net::UnixDatagram,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

type Pair = [LaunchIdentity; 2];
const RETRIES: u8 = 32;

#[derive(Default)]
struct State {
    sent: Option<Pair>,
    pending: Option<(Pair, u8)>,
}

fn transient(error: &io::Error) -> bool {
    // Darwin returns ENOBUFS (sys/errno.h) on a full local datagram queue.
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
        || (cfg!(target_os = "macos") && error.raw_os_error() == Some(55))
}

impl State {
    fn replace_pending(&mut self, pair: Pair) -> Option<Pair> {
        let Some((waiting, remaining)) = self.pending.as_mut() else {
            return Some(pair);
        };
        if *waiting != pair {
            *waiting = pair;
            *remaining = RETRIES;
        }
        None
    }

    fn attempt(&mut self, socket: &UnixDatagram, pair: Pair, remaining: u8) {
        if self.sent.as_ref() == Some(&pair) {
            return;
        }
        match send_pair(socket, &pair) {
            Ok(()) => self.sent = Some(pair),
            Err(e) if remaining > 0 && transient(&e) => {
                self.pending = Some((pair, remaining - 1));
            }
            Err(_) => {}
        }
    }
}

pub(super) struct Registration {
    socket: UnixDatagram,
    state: Arc<Mutex<State>>,
    retry: Option<thread::JoinHandle<()>>,
}

impl Registration {
    pub(super) fn new(socket: UnixDatagram) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self { socket, state: Arc::default(), retry: None })
    }

    pub(super) fn publish(&mut self, pair: Pair) {
        let Ok(mut state) = self.state.lock() else { return };
        // An active sender owns exactly one slot. Replace its unsent pair
        // instead of racing another write or queueing obsolete generations.
        let Some(pair) = state.replace_pending(pair) else { return };
        state.attempt(&self.socket, pair, RETRIES);
        if state.pending.is_none() {
            return;
        }
        let shared = Arc::clone(&self.state);
        let task = self.socket.try_clone().and_then(|socket| {
            thread::Builder::new().name("save-registration".into()).spawn(move || loop {
                thread::sleep(Duration::from_millis(2));
                let Ok(mut state) = shared.lock() else { return };
                let Some((pair, remaining)) = state.pending.take() else { return };
                state.attempt(&socket, pair, remaining);
                if state.pending.is_none() {
                    return;
                }
            })
        });
        self.retry = task.ok();
        if self.retry.is_none() {
            state.pending = None;
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // A normal shutdown can drain the bounded tail. A crash still has
        // no proof for any registration that did not reach the manager.
        if let Some(thread) = self.retry.take() {
            let _ = thread.join();
        }
    }
}
