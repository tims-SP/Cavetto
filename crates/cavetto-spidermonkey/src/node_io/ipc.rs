//! Linux-only seqpacket IPC for node_io.
use super::{Emitter, Event};
use nix::{
    sys::socket::{AddressFamily, SockFlag, SockType},
    sys::socket::{Shutdown, shutdown},
};
use serde_json::{Value, json};
use std::{
    io,
    os::fd::{AsRawFd, OwnedFd},
    sync::Arc,
};
use tokio::{io::unix::AsyncFd, sync::Semaphore};

const MAX_PACKET: usize = 65536;
const MAX_BUFFER: usize = MAX_PACKET + 1;
const MAX_INFLIGHT: usize = 16;

pub(super) fn pair() -> io::Result<(OwnedFd, OwnedFd)> {
    let (a, b) = nix::sys::socket::socketpair(
        AddressFamily::Unix,
        SockType::SeqPacket,
        None,
        SockFlag::SOCK_CLOEXEC | SockFlag::SOCK_NONBLOCK,
    )
    .map_err(io::Error::from)?;
    Ok((a, b))
}

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use std::{mem::MaybeUninit, os::fd::AsFd};
use tokio::net::TcpListener;

// Pass a kernel reference, never authorize a connection from a reported port.
// The peer only uses this duplicate to pin the endpoint during connect.
fn send_frame(fd: &OwnedFd, data: &[u8], listener: Option<&TcpListener>) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let fds;
    let mut control = SendAncillaryBuffer::new(&mut space);
    if let Some(socket) = listener {
        if !socket.local_addr()?.ip().is_loopback() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        fds = [socket.as_fd()];
        if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let sent = sendmsg(
        fd,
        &[io::IoSlice::new(data)],
        &mut control,
        SendFlags::NOSIGNAL | SendFlags::DONTWAIT,
    )?;
    if sent != data.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    Ok(())
}

fn receive_frame(fd: &OwnedFd, buf: &mut [u8]) -> io::Result<(usize, Option<Arc<TcpListener>>)> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let msg = recvmsg(
        fd,
        &mut [io::IoSliceMut::new(buf)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT,
    )?;
    if msg
        .flags
        .intersects(ReturnFlags::CTRUNC | ReturnFlags::TRUNC)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut listener = None;
    for ancillary in control.drain() {
        if let RecvAncillaryMessage::ScmRights(fds) = ancillary {
            for fd in fds {
                let socket = std::net::TcpListener::from(fd);
                if listener.is_some() || !socket.local_addr()?.ip().is_loopback() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                listener = Some(Arc::new(TcpListener::from_std(socket)?));
            }
        }
    }
    Ok((msg.bytes, listener))
}

pub(super) struct Channel {
    pub(super) listener: Option<Arc<TcpListener>>,
    fd: Arc<AsyncFd<OwnedFd>>,
    _reference: Option<super::TaskReference>,
}

impl Channel {
    pub(super) fn start(
        fd: OwnedFd,
        id: u64,
        emitter: Emitter,
        runtime: &tokio::runtime::Handle,
    ) -> io::Result<(Self, tokio::task::JoinHandle<()>)> {
        let _entered = runtime.enter();
        // SAFETY: AsyncFd owns this OwnedFd. We only borrow it for send,
        // recv and shutdown, which never change or close the descriptor.
        let fd = Arc::new(unsafe { AsyncFd::register(fd) }?);
        let permit = Arc::new(Semaphore::new(MAX_INFLIGHT));
        let channel = Self {
            fd: Arc::clone(&fd),
            listener: None,
            _reference: (id == 0).then(|| super::TaskReference::new(&emitter.metrics)),
        };
        let handle = runtime.spawn(async move {
            let mut buf = vec![0u8; MAX_BUFFER];

            loop {
                let mut guard = match fd.readable().await {
                    Ok(guard) => guard,
                    Err(_) => break,
                };
                let result = guard.try_io(|inner| receive_frame(inner.get_ref(), &mut buf));
                let (n, listener) = match result {
                    Ok(Ok(value)) => value,
                    Ok(Err(_)) => break,
                    Err(_) => continue,
                };
                if n == 0 {
                    break;
                }
                if n > MAX_PACKET {
                    break;
                }
                let packet: Value = match serde_json::from_slice(&buf[..n]) {
                    Ok(v @ Value::Array(_)) => v,
                    _ => break,
                };
                let Ok(permit) = permit.clone().acquire_owned().await else {
                    break;
                };
                emitter.send(Event::Cluster(id, packet, Some(permit), listener));
            }
            emitter.send(Event::Cluster(id, json!(["closed"]), None, None));
        });
        Ok((channel, handle))
    }

    pub(super) fn send(
        &self,
        packet: &Value,
        listener: Option<&TcpListener>,
    ) -> Result<bool, String> {
        let data = serde_json::to_vec(packet).map_err(|e| e.to_string())?;
        if data.len() > MAX_PACKET {
            return Err("EMSGSIZE: IPC packet exceeds 64 KiB".into());
        }
        send_frame(self.fd.get_ref(), &data, listener).map_err(|e| match e.kind() {
            io::ErrorKind::WouldBlock => "EAGAIN: IPC buffer full",
            _ => "EPIPE: IPC channel closed",
        })?;
        Ok(true)
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        let _ = shutdown(self.fd.get_ref().as_raw_fd(), Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn listener_rights_pin_only_the_kernel_selected_address() {
        let (a, b) = pair().unwrap();
        let original = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = original.local_addr().unwrap();
        send_frame(&a, b"pin", Some(&original)).unwrap();
        drop(original);
        let (size, listener) = receive_frame(&b, &mut [0; 8]).unwrap();
        assert_eq!(size, 3);
        assert_eq!(listener.as_ref().unwrap().local_addr().unwrap(), addr);
        assert!(std::net::TcpListener::bind(addr).is_err());
        drop(listener);
        assert!(std::net::TcpListener::bind(addr).is_ok());
    }
    #[tokio::test]
    async fn preserves_boundaries_and_reports_eof_after_pending_frames() {
        let (a, b) = pair().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let emitter = Emitter {
            tx,
            metrics: Arc::default(),
            wake: Arc::default(),
        };
        let runtime = tokio::runtime::Handle::current();
        let (sender, _reader) = Channel::start(a, 1, emitter.clone(), &runtime).unwrap();
        let (_receiver, reader) = Channel::start(b, 0, emitter, &runtime).unwrap();
        let limit = json!(["x".repeat(MAX_PACKET - 4)]);
        assert!(
            sender
                .send(&json!(["x".repeat(MAX_PACKET - 3)]), None)
                .unwrap_err()
                .starts_with("EMSGSIZE")
        );
        sender.send(&limit, None).unwrap();
        sender.send(&json!(["message", 42]), None).unwrap();
        drop(sender);
        tokio::time::timeout(std::time::Duration::from_secs(3), reader)
            .await
            .unwrap()
            .unwrap();
        let mut seen = Vec::new();
        while let Ok(event) = rx.try_recv() {
            if let Event::Cluster(0, data, _, _) = event {
                seen.push(data);
            }
        }
        assert_eq!(seen, vec![limit, json!(["message", 42]), json!(["closed"])]);
    }
}
