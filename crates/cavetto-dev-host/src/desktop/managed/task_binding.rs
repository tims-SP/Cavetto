//! Private datagrams on the endpoint of one managed launch.

use super::MAX_RECEIPT_BYTES;
use cavetto_core::tasks::TaskId;
use serde::{Deserialize, Serialize};
use std::{
    io,
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};
use uuid::Uuid;

const ROUND_TIMEOUT: Duration = Duration::from_secs(2);
const LEASE_POLL: Duration = Duration::from_millis(250);

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Round {
    task: TaskId,
    sequence: u64,
    challenge: [u8; 16],
}

struct Pending {
    round: Round,
    approval: [u8; 32],
    expires: Instant,
}

pub(super) struct Reply {
    approval: [u8; 32],
    expires: Instant,
}

impl Reply {
    pub(super) fn matches_approval(self, approval: Option<[u8; 32]>) -> bool {
        approval == Some(self.approval) && Instant::now() < self.expires
    }
}

#[derive(Default)]
pub(super) struct TaskBinding {
    sequence: u64,
    pending: Option<Pending>,
}

pub(super) fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "managed task binding denied",
    )
}

impl TaskBinding {
    pub(super) fn begin(
        &mut self,
        socket: &UnixDatagram,
        task: &TaskId,
        approval: [u8; 32],
    ) -> io::Result<()> {
        let now = Instant::now();
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| now < pending.expires)
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.pending = None;
        Uuid::parse_str(task.as_str()).map_err(|_| denied())?;
        self.sequence = self.sequence.checked_add(1).ok_or_else(denied)?;
        let round = Round {
            task: task.clone(),
            sequence: self.sequence,
            challenge: *Uuid::new_v4().as_bytes(),
        };
        send(socket, &round)?;
        self.pending = Some(Pending {
            round,
            approval,
            expires: now + ROUND_TIMEOUT,
        });
        Ok(())
    }

    pub(super) fn poll(
        &mut self,
        socket: &UnixDatagram,
        task: &TaskId,
    ) -> io::Result<Option<Reply>> {
        let pending = self.pending.as_ref().ok_or_else(denied)?;
        if pending.round.task != *task {
            return Err(denied());
        }
        if Instant::now() >= pending.expires {
            self.pending = None;
            return Err(io::ErrorKind::TimedOut.into());
        }
        let reply = match receive(socket) {
            Ok(Some(reply)) => reply,
            Ok(None) => return Ok(None),
            Err(error) => {
                self.pending = None;
                return Err(error);
            }
        };
        if reply.sequence < pending.round.sequence {
            return Ok(None);
        }
        let pending = self.pending.take().ok_or_else(denied)?;
        if reply != pending.round || Instant::now() >= pending.expires {
            return Err(denied());
        }
        Ok(Some(Reply {
            approval: pending.approval,
            expires: pending.expires,
        }))
    }
}

/// The child proves that this request reached the current verified launch.
/// Neither the task's contents nor the host's approval travel on this socket.
pub(super) fn serve(socket: UnixDatagram, owns_live_lease: impl Fn() -> bool) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(LEASE_POLL))?;
    socket.set_write_timeout(Some(LEASE_POLL))?;
    let mut sequence = 0;
    while owns_live_lease() {
        let Some(round) = receive(&socket)? else {
            continue;
        };
        if round.sequence <= sequence || Uuid::parse_str(round.task.as_str()).is_err() {
            continue;
        }
        if !owns_live_lease() {
            break;
        }
        sequence = round.sequence;
        send(&socket, &round)?;
    }
    Ok(())
}

fn send(socket: &UnixDatagram, value: &Round) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_RECEIPT_BYTES {
        return Err(denied());
    }
    socket.send(&bytes)?;
    Ok(())
}

fn receive(socket: &UnixDatagram) -> io::Result<Option<Round>> {
    let mut bytes = [0; MAX_RECEIPT_BYTES + 1];
    match socket.recv(&mut bytes) {
        Ok(size) if size <= MAX_RECEIPT_BYTES => serde_json::from_slice(&bytes[..size])
            .map(Some)
            .map_err(|_| denied()),
        Ok(_) => Err(denied()),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> TaskId {
        TaskId::new(Uuid::new_v4().to_string())
    }

    #[test]
    fn expired_replayed_and_foreign_rounds_do_not_produce_a_binding() {
        let (host, child) = UnixDatagram::pair().unwrap();
        host.set_nonblocking(true).unwrap();
        let mut binding = TaskBinding::default();
        let task = task();

        binding.begin(&host, &task, [1; 32]).unwrap();
        let prior = receive(&child).unwrap().unwrap();
        binding.pending.as_mut().unwrap().expires = Instant::now();
        send(&child, &prior).unwrap();
        assert!(matches!(
            binding.poll(&host, &task),
            Err(error) if error.kind() == io::ErrorKind::TimedOut
        ));

        binding.begin(&host, &task, [2; 32]).unwrap();
        let current = receive(&child).unwrap().unwrap();
        assert!(binding.poll(&host, &task).unwrap().is_none());
        send(&child, &current).unwrap();
        assert!(binding
            .poll(&host, &task)
            .unwrap()
            .unwrap()
            .matches_approval(Some([2; 32])));
        assert!(binding.poll(&host, &task).is_err());

        let (other_host, other_child) = UnixDatagram::pair().unwrap();
        let mut other_binding = TaskBinding::default();
        other_binding.begin(&other_host, &task, [3; 32]).unwrap();
        let mut foreign = prior;
        foreign.sequence = 1;
        send(&other_child, &foreign).unwrap();
        assert!(other_binding.poll(&other_host, &task).is_err());
    }
}
