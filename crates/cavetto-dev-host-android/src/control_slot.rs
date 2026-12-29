//! Ownership of the Android dev host's fixed loopback control endpoint.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Condvar, Mutex,
};

pub(crate) struct ControlSlot {
    reserved: Mutex<bool>,
    changed: Condvar,
}

impl ControlSlot {
    pub(crate) const fn new() -> Self {
        Self {
            reserved: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn waiter(&self) -> ControlWait<'_> {
        ControlWait {
            slot: self,
            cancelled: AtomicBool::new(false),
        }
    }
}

pub(crate) struct ControlWait<'a> {
    slot: &'a ControlSlot,
    cancelled: AtomicBool,
}

impl<'a> ControlWait<'a> {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn cancel(&self) {
        // Serialize cancellation with the wait predicate to avoid lost wakes.
        let _reserved = self.slot.reserved.lock().unwrap_or_else(|e| e.into_inner());
        self.cancelled.store(true, Ordering::Release);
        self.slot.changed.notify_all();
    }

    // Wait on the background reaper; reserve before any TLS or discovery
    // writes. Neither binding nor server teardown holds the slot mutex.
    pub(crate) fn attach<T, E>(
        &self,
        attach: impl FnOnce() -> Result<Option<T>, E>,
    ) -> Result<Option<ControlAttachment<'a, T>>, E> {
        let mut reserved = self.slot.reserved.lock().unwrap_or_else(|e| e.into_inner());
        reserved = self
            .slot
            .changed
            .wait_while(reserved, |reserved| *reserved && !self.is_cancelled())
            .unwrap_or_else(|e| e.into_inner());
        if self.is_cancelled() {
            return Ok(None);
        }
        *reserved = true;
        drop(reserved);
        let reservation = Reservation(self.slot);
        Ok(attach()?.map(|server| ControlAttachment {
            server,
            _reservation: reservation,
        }))
    }
}

pub(crate) struct ControlAttachment<'a, T> {
    // Drop the server and its publication before allowing another attach.
    server: T,
    _reservation: Reservation<'a>,
}

impl<T> ControlAttachment<'_, T> {
    pub(crate) fn server(&self) -> &T {
        &self.server
    }
}

struct Reservation<'a>(&'a ControlSlot);

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut reserved = self.0.reserved.lock().unwrap_or_else(|e| e.into_inner());
        *reserved = false;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{self, ErrorKind},
        net::{TcpListener, TcpStream},
        sync::{mpsc, Arc},
        thread,
        time::Duration,
    };

    const TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn the_same_waiter_binds_the_released_address_and_reports_ready() {
        let slot = ControlSlot::new();
        thread::scope(|scope| {
            let old = slot
                .waiter()
                .attach(|| TcpListener::bind(("127.0.0.1", 0)).map(Some))
                .unwrap()
                .unwrap();
            let address = old.server().local_addr().unwrap();
            assert_eq!(
                TcpListener::bind(address).unwrap_err().kind(),
                ErrorKind::AddrInUse
            );

            let candidate = slot.waiter();
            let (started, start) = mpsc::channel();
            let (ready, result) = mpsc::channel();
            let worker = scope.spawn(move || {
                started.send(()).unwrap();
                let new = candidate
                    .attach(|| TcpListener::bind(address).map(Some))
                    .unwrap()
                    .unwrap();
                ready.send(new.server().local_addr().unwrap()).unwrap();
                new
            });
            start.recv_timeout(TIMEOUT).unwrap();
            assert!(matches!(result.try_recv(), Err(mpsc::TryRecvError::Empty)));
            drop(old);
            assert_eq!(result.recv_timeout(TIMEOUT).unwrap(), address);
            let new = worker.join().unwrap();
            let _client = TcpStream::connect_timeout(&address, TIMEOUT).unwrap();
            let _accepted = new.server().accept().unwrap();
        });
    }

    #[test]
    fn cancelling_a_waiter_keeps_the_old_listener_and_skips_attachment() {
        let slot = ControlSlot::new();
        thread::scope(|scope| {
            let old = slot
                .waiter()
                .attach(|| TcpListener::bind(("127.0.0.1", 0)).map(Some))
                .unwrap()
                .unwrap();
            let candidate = Arc::new(slot.waiter());
            let waiting = Arc::clone(&candidate);
            let (started, start) = mpsc::channel();
            let (done, result) = mpsc::channel();
            scope.spawn(move || {
                started.send(()).unwrap();
                let cancelled = waiting
                    .attach::<TcpListener, io::Error>(|| {
                        panic!("cancelled candidate must not bind")
                    })
                    .unwrap();
                done.send(cancelled.is_none()).unwrap();
            });
            start.recv_timeout(TIMEOUT).unwrap();
            candidate.cancel();
            assert!(result.recv_timeout(TIMEOUT).unwrap());
            let _client =
                TcpStream::connect_timeout(&old.server().local_addr().unwrap(), TIMEOUT).unwrap();
            let _accepted = old.server().accept().unwrap();
        });
    }

    #[test]
    fn a_failed_takeover_releases_the_slot_for_a_later_waiter() {
        let slot = ControlSlot::new();
        let external = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = external.local_addr().unwrap();
        let failed = slot
            .waiter()
            .attach(|| TcpListener::bind(address).map(Some));
        assert!(matches!(failed, Err(error) if error.kind() == ErrorKind::AddrInUse));
        drop(external);
        let next = slot
            .waiter()
            .attach(|| TcpListener::bind(address).map(Some))
            .unwrap()
            .unwrap();
        assert_eq!(next.server().local_addr().unwrap(), address);
    }
}
