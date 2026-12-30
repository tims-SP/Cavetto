//! The Worker owner and receiveMessageOnPort take from one bounded FIFO.
//! Keep only route IDs beside std's channel, never a second payload queue or
//! a prefetched message that would release a slot before it was consumed.
//! Spec: docs/specs/node-compat.md
use super::{Inbox, Outgoing};
use std::{
    collections::VecDeque,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

// None is a control/legacy frame. Zero denotes the ordinary parentPort.
// The two signs give each end its own space for transferred port tickets.
pub(crate) trait Routed {
    fn route(&self) -> Option<i64>;
}
impl Routed for Inbox {
    fn route(&self) -> Option<i64> {
        match self {
            Self::Packet(packet) => Some(packet.port.unwrap_or(0)),
            _ => None,
        }
    }
}
impl Routed for Outgoing {
    fn route(&self) -> Option<i64> {
        match self {
            Self::Message(packet) => packet.port,
            _ => None,
        }
    }
}

type Routes = Arc<Mutex<VecDeque<Option<i64>>>>;

pub(crate) struct Sender<T> {
    tx: mpsc::SyncSender<T>,
    routes: Routes,
}
pub(crate) struct Receiver<T> {
    rx: Mutex<mpsc::Receiver<T>>,
    routes: Routes,
}

pub(super) fn channel<T>(capacity: usize) -> (Arc<Sender<T>>, Arc<Receiver<T>>) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    let routes = Arc::new(Mutex::new(VecDeque::with_capacity(capacity)));
    let sender = Sender {
        tx,
        routes: routes.clone(),
    };
    let receiver = Receiver {
        rx: Mutex::new(rx),
        routes,
    };
    (Arc::new(sender), Arc::new(receiver))
}

impl<T: Routed> Sender<T> {
    pub(crate) fn try_send(&self, value: T) -> Result<(), mpsc::TrySendError<T>> {
        let mut routes = self.routes.lock().expect("worker routes");
        let route = value.route();
        self.tx.try_send(value)?;
        routes.push_back(route);
        Ok(())
    }
}

impl Sender<Outgoing> {
    // Only the owner sends blocking frames, before entering the child or
    // after its turn has completed. No other writer can then be active.
    // Publish the non-selectable marker before waiting for capacity, with
    // the lock released so a normal receive can always make progress.
    pub(super) fn send(&self, value: Outgoing) -> Result<(), mpsc::SendError<Outgoing>> {
        self.routes
            .lock()
            .expect("worker routes")
            .push_back(value.route());
        self.tx.send(value)
    }
}

impl<T> Receiver<T> {
    fn pop<E>(&self, take: impl FnOnce(&mpsc::Receiver<T>) -> Result<T, E>) -> Result<T, E> {
        let rx = self.rx.lock().expect("worker receiver");
        let item = take(&rx)?;
        self.routes.lock().expect("worker routes").pop_front();
        Ok(item)
    }

    pub(super) fn recv(&self) -> Result<T, mpsc::RecvError> {
        self.pop(mpsc::Receiver::recv)
    }
    pub(super) fn recv_timeout(&self, wait: Duration) -> Result<T, mpsc::RecvTimeoutError> {
        self.pop(|rx| rx.recv_timeout(wait))
    }
    pub(super) fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.pop(mpsc::Receiver::try_recv)
    }

    // Never wait for an owner turn or bypass an earlier message. In
    // particular, service frames cannot be consumed by a public JS caller.
    pub(crate) fn take(&self, id: i64) -> Option<T> {
        let rx = self.rx.try_lock().ok()?;
        let mut routes = self.routes.try_lock().ok()?;
        if routes.front() != Some(&Some(id)) {
            return None;
        }
        let item = rx.try_recv().ok()?;
        routes.pop_front();
        Some(item)
    }
}
