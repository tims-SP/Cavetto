//! Ownership of the Android dev host's fixed loopback control endpoint.

use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) struct ControlSlot {
    reserved: AtomicBool,
}

impl ControlSlot {
    pub(crate) const fn new() -> Self {
        Self {
            reserved: AtomicBool::new(false),
        }
    }

    // Reserve before attaching. Attaching can write discovery and TLS state
    // even before the control server has returned its ready record.
    pub(crate) fn try_attach<T, E>(
        &self,
        attach: impl FnOnce() -> Result<Option<T>, E>,
    ) -> Result<Option<ControlAttachment<'_, T>>, E> {
        if self
            .reserved
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Ok(None);
        }
        let reservation = Reservation(self);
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
        self.0.reserved.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{self, ErrorKind, Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };

    #[test]
    fn overlapping_hosts_leave_the_old_listener_available_until_it_is_released() {
        let slot = ControlSlot::new();
        let old = slot
            .try_attach(|| TcpListener::bind(("127.0.0.1", 0)).map(Some))
            .unwrap()
            .unwrap();
        let address = old.server().local_addr().unwrap();

        assert_eq!(
            TcpListener::bind(address).unwrap_err().kind(),
            ErrorKind::AddrInUse
        );
        let candidate = slot
            .try_attach::<TcpListener, io::Error>(|| panic!("must not attach over a live host"))
            .unwrap();
        assert!(candidate.is_none());

        // The skipped (or subsequently cancelled) candidate leaves the old
        // listener and its accepted connections intact.
        let mut client = TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (mut connection, _) = old.server().accept().unwrap();
        connection.write_all(b"old").unwrap();
        let mut marker = [0; 3];
        client.read_exact(&mut marker).unwrap();
        assert_eq!(&marker, b"old");

        drop(client);
        drop(connection);
        drop(old);

        // Probe another address to avoid TCP TIME_WAIT affecting a portable test.
        let next = slot.try_attach(|| TcpListener::bind(("127.0.0.1", 0)).map(Some));
        assert!(next.unwrap().is_some());
    }

    #[test]
    fn an_external_bind_failure_does_not_keep_the_reservation() {
        let slot = ControlSlot::new();
        let external = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = external.local_addr().unwrap();
        let failed = slot.try_attach(|| TcpListener::bind(address).map(Some));
        assert!(matches!(failed, Err(error) if error.kind() == ErrorKind::AddrInUse));

        drop(external);
        let next = slot
            .try_attach(|| TcpListener::bind(address).map(Some))
            .unwrap()
            .unwrap();
        assert_eq!(next.server().local_addr().unwrap(), address);
    }
}
