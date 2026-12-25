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
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    ) || (cfg!(target_os = "macos") && error.raw_os_error() == Some(55))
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
    // Dropping this handle detaches the bounded sender. It owns just the
    // channel clone and one pending slot, never the UI or its workspace.
    retry: Option<thread::JoinHandle<()>>,
}

impl Registration {
    pub(super) fn new(socket: UnixDatagram) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            state: Arc::default(),
            retry: None,
        })
    }

    pub(super) fn publish(&mut self, pair: Pair) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        // An active sender owns exactly one slot. Replace its unsent pair
        // instead of racing another write or queueing obsolete generations.
        let Some(pair) = state.replace_pending(pair) else {
            return;
        };
        state.attempt(&self.socket, pair, RETRIES);
        if state.pending.is_none() {
            return;
        }
        let shared = Arc::clone(&self.state);
        let task = self.socket.try_clone().and_then(|socket| {
            thread::Builder::new()
                .name("save-registration".into())
                .spawn(move || loop {
                    thread::sleep(Duration::from_millis(2));
                    let Ok(mut state) = shared.lock() else { return };
                    let Some((pair, remaining)) = state.pending.take() else {
                        return;
                    };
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

#[cfg(test)]
mod tests {
    use super::super::MAX_RECEIPT_BYTES;
    use super::*;
    fn pair(a: &str, b: &str) -> Pair {
        let identity = |id: &str, generation: &str| LaunchIdentity {
            app: id.to_owned(),
            installation: format!("{id}-install"),
            version: 1,
            publisher: "1".repeat(64),
            digest: "2".repeat(64),
            generation: generation.to_owned(),
        };

        [
            identity("org.example.board", a),
            identity("org.example.files", b),
        ]
    }

    #[cfg(target_os = "linux")]
    fn saturated_channel() -> io::Result<(UnixDatagram, UnixDatagram, usize)> {
        let (rx, tx) = UnixDatagram::pair()?;
        tx.set_nonblocking(true)?;
        rx.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
        let mut sent = 0;
        loop {
            match send_pair(&tx, &pair("board-1", "files-1")) {
                Ok(()) => sent += 1,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
            assert!(sent < 16384, "expected a bounded datagram queue");
        }
        assert!(sent > 0);
        Ok((rx, tx, sent))
    }
    #[test]
    fn registration_tracks_both_generations_and_retries_an_unsent_pair() -> io::Result<()> {
        let (rx, tx) = UnixDatagram::pair()?;
        rx.set_nonblocking(true)?;
        let mut sender = Registration::new(UnixDatagram::unbound()?)?;
        sender.publish(pair("a1", "b1"));
        assert!(sender.state.lock().unwrap().sent.is_none());
        tx.set_nonblocking(true)?;
        sender.socket = tx;
        let mut bytes = [0_u8; MAX_RECEIPT_BYTES];
        for (caller, receiver) in [("a1", "b1"), ("a2", "b1"), ("a2", "b2")] {
            sender.publish(pair(caller, receiver));
            let len = rx.recv(&mut bytes)?;
            let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
            assert_eq!(a.generation, caller);
            assert_eq!(b.generation, receiver);
            sender.publish(pair(caller, receiver));
            assert_eq!(
                rx.recv(&mut bytes).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_last_registered_pair_reaches_a_resumed_manager_without_another_gesture() -> io::Result<()>
    {
        let (rx, tx, sent) = saturated_channel()?;
        let mut sender = Registration::new(tx)?;
        sender.publish(pair("board-2", "files-1"));
        sender.publish(pair("board-2", "files-2"));
        let mut bytes = [0; MAX_RECEIPT_BYTES];
        for _ in 0..sent {
            let len = rx.recv(&mut bytes)?;
            let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
            assert_eq!(a.generation, "board-1");
            assert_eq!(b.generation, "files-1");
        }
        let len = rx
            .recv(&mut bytes)
            .expect("lost final registration after transient queue pressure");
        let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
        assert_eq!(a.generation, "board-2");
        assert_eq!(b.generation, "files-2");
        Ok(())
    }

    #[test]
    fn a_duplicate_does_not_extend_pressure_and_a_reversion_discards_the_waiting_pair(
    ) -> io::Result<()> {
        let (rx, tx) = UnixDatagram::pair()?;
        rx.set_nonblocking(true)?;
        tx.set_nonblocking(true)?;
        let mut state = State {
            sent: Some(pair("board-1", "files-1")),
            pending: Some((pair("board-2", "files-1"), 1)),
        };
        assert!(state.replace_pending(pair("board-2", "files-1")).is_none());
        assert_eq!(state.pending.as_ref().unwrap().1, 1);
        assert!(state.replace_pending(pair("board-1", "files-1")).is_none());
        let (latest, remaining) = state.pending.take().unwrap();
        state.attempt(&tx, latest, remaining);
        assert!(state.pending.is_none());
        assert!(state.sent == Some(pair("board-1", "files-1")));
        assert_eq!(
            rx.recv(&mut [0; 1]).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stalled_manager_exhausts_the_retry_budget_without_claiming_delivery() -> io::Result<()> {
        let (_rx, tx, _) = saturated_channel()?;
        let mut sender = Registration::new(tx)?;
        sender.publish(pair("board-2", "files-2"));
        sender
            .retry
            .take()
            .expect("missing pressure retry")
            .join()
            .unwrap();
        {
            let state = sender.state.lock().unwrap();
            assert!(state.sent.is_none() && state.pending.is_none());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_resumed_manager_can_read_the_last_registration_after_workspace_disposal() -> io::Result<()>
    {
        let (rx, tx, sent) = saturated_channel()?;
        let mut sender = Registration::new(tx)?;
        sender.publish(pair("board-9", "files-9"));
        // Resume reading only after the workspace has dropped its observer.
        // Waiting for the worker here would exhaust the whole retry budget.
        drop(sender);
        let mut bytes = [0; MAX_RECEIPT_BYTES];
        for _ in 0..sent {
            rx.recv(&mut bytes)?;
        }
        let len = rx
            .recv(&mut bytes)
            .expect("disposal prevented delivery to the resumed manager");
        let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
        assert_eq!(a.generation, "board-9");
        assert_eq!(b.generation, "files-9");
        Ok(())
    }
}
