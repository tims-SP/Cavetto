//! Fixed loopback peers use OS-connected sockets. In instance-local mode
//! each send and receive is checked against the owning NodeIo registry.
use super::{
    cancelled, Command, Event, NodeIo, Resource, Socket, SocketLease, MAX_QUEUE, UDP_CAPABILITY,
};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    sync::{atomic::Ordering, Arc},
};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
};

pub(super) const MAX_PAYLOAD: usize = 65_507;

pub(crate) fn scope(local: SocketAddr, peer: SocketAddr) -> String {
    format!("{local}>{peer}")
}

pub(super) fn address(endpoint: SocketAddr) -> Value {
    json!({"address": endpoint.ip().to_string(), "port": endpoint.port(),
           "family": if endpoint.is_ipv4() { "IPv4" } else { "IPv6" }})
}

impl NodeIo {
    pub(crate) fn udp_option(&self, id: u64, op: &str, value: Option<u32>) -> Result<Value, &'static str> {
        self.valid(id).ok_or("EBADF: datagram socket is closed")?;
        let socket = if self.udp_id == Some(id) {
            self.fixed_udp.upgrade()
        } else {
            self.local_udp.get(&id).cloned()
        }.ok_or("EBADF: expected a bound datagram socket")?;
        let sock = socket2::SockRef::from(socket.as_ref());
        let ipv6 = socket.local_addr().map_err(|_| "EBADF: socket address")?.is_ipv6();
        let result = match (op, value) {
            ("recv", None) => sock.recv_buffer_size().map(|n| json!(n)),
            ("send", None) => sock.send_buffer_size().map(|n| json!(n)),
            ("recv", Some(n)) => sock.set_recv_buffer_size(n as usize).map(|_| Value::Null),
            ("send", Some(n)) => sock.set_send_buffer_size(n as usize).map(|_| Value::Null),
            ("ttl", Some(n @ 1..=255)) => {
                if ipv6 { sock.set_unicast_hops_v6(n) } else { sock.set_ttl_v4(n) }
                    .map(|_| json!(n))
            }
            ("broadcast", Some(n)) => sock.set_broadcast(n != 0).map(|_| Value::Null),
            ("multicast_ttl", Some(n @ 0..=255)) => {
                if ipv6 { sock.set_multicast_hops_v6(n) } else { sock.set_multicast_ttl_v4(n) }
                    .map(|_| json!(n))
            }
            ("multicast_loop", Some(n)) => {
                if ipv6 { sock.set_multicast_loop_v6(n != 0) } else { sock.set_multicast_loop_v4(n != 0) }
                    .map(|_| json!(n != 0))
            }
            _ => return Err("EINVAL: invalid datagram socket option"),
        };
        result.map_err(|_| "EINVAL: cannot apply datagram socket option")
    }

    pub(crate) fn bind_udp(
        &mut self,
        local: SocketAddr,
        granted: Option<(SocketAddr, SocketAddr)>,
    ) -> std::io::Result<Value> {
        use std::io::{Error, ErrorKind};
        let denied = || Error::from(ErrorKind::PermissionDenied);
        if local.port() != 0 && self.local_udp.iter().any(|(id, socket)| {
            self.valid(*id).is_some() && socket.local_addr().ok() == Some(local)
        }) {
            return Err(ErrorKind::AddrInUse.into());
        }
        let (_, peer) = granted
            .filter(|(allowed, peer)| {
                local == *allowed
                    && local.ip().is_loopback()
                    && peer.ip().is_loopback()
                    && local.is_ipv4() == peer.is_ipv4()
                    && (peer.port() != 0 || local == *peer)
            })
            .ok_or_else(denied)?;
        let key = scope(local, peer);
        if !self
            .permissions
            .evaluate(&self.ctx, UDP_CAPABILITY, Some(&key), None, false)
            .allowed
        {
            return Err(denied());
        }
        let local_only = peer.port() == 0;
        if !local_only && self.udp_id.is_some_and(|id| self.valid(id).is_some()) {
            return Err(ErrorKind::AddrInUse.into());
        }
        let lease = SocketLease::admit(&self.metrics).map_err(Error::other)?;
        let (cancel, rx) = watch::channel(false);
        let signal = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                UDP_CAPABILITY,
                &self.ctx.generation_id,
                &key,
                "udp.socket",
                Arc::new(move || {
                    signal.send_replace(true);
                }),
            )
            .map_err(|_| denied())?;
        let id = self.next;
        self.next += 1;
        let resource = Resource {
            _lease: lease,
            id,
            handle: handle.clone(),
            generation: self.ctx.generation_id.clone(),
            permissions: self.permissions.clone(),
            metrics: self.metrics.clone(),
            emitter: self.emitter.clone(),
            error: String::new(),
        };
        let sock = std::net::UdpSocket::bind(local)?;
        if !local_only { sock.connect(peer)?; }
        sock.set_nonblocking(true)?;
        let bound = sock.local_addr()?;
        let socket = {
            let _guard = self.runtime.enter();
            Arc::new(UdpSocket::from_std(sock)?)
        };
        if *cancel.borrow() {
            return Err(denied());
        }
        let (tx, commands) = mpsc::channel(MAX_QUEUE);
        self.sockets.insert(
            id,
            Socket {
                tx,
                cancel,
                handle,
                read_credit: false,
            },
        );
        if local_only {
            self.local_udp.insert(id, socket.clone());
        } else {
            self.udp_id = Some(id);
            self.fixed_udp = Arc::downgrade(&socket);
        }
        self.runtime.spawn(drive(resource, socket, commands, rx, local_only));
        Ok(json!({"id":id, "local":address(bound), "peer":address(peer)}))
    }
}

async fn drive(
    mut resource: Resource,
    socket: Arc<UdpSocket>,
    mut commands: mpsc::Receiver<Command>,
    mut cancel: watch::Receiver<bool>,
    local_only: bool,
) {
    let id = resource.id;
    let mut data = vec![0; MAX_PAYLOAD + 1];
    let mut reading = false;
    // At most one inbound message per JS read credit. Writes use the same
    // bounded channel and aggregate payload budget as stream sockets.
    let work = async {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Resume) => reading = true,
                    Some(Command::Datagram(cb, bytes, peer)) if local_only => {
                        let dest = peer.local_addr().map_err(|_| "EIO: peer address")?;
                        let sent = tokio::time::timeout(std::time::Duration::from_secs(5), socket.send_to(&bytes.data, dest))
                            .await.map_err(|_| "ETIMEDOUT: datagram send")?
                            .map_err(|_| "EIO: datagram send")?;
                        resource.metrics.written.fetch_add(sent as u64, Ordering::Relaxed);
                        resource.emitter.send(Event::Write(id, cb));
                    }
                    Some(Command::Write(cb, bytes)) if !local_only => {
                        let sent = tokio::time::timeout(std::time::Duration::from_secs(5), socket.send(&bytes.data))
                            .await.map_err(|_| "ETIMEDOUT: datagram send")?
                            .map_err(|_| "EIO: datagram send")?;
                        resource.metrics.written.fetch_add(sent as u64, Ordering::Relaxed);
                        resource.emitter.send(Event::Write(id, cb));
                    }
                    _ => return Ok::<_, &'static str>(()),
                },
                received = socket.recv_from(&mut data), if reading => {
                    let (n, source) = received.map_err(|_| "EIO: datagram receive")?;
                    if n > MAX_PAYLOAD { return Err("EMSGSIZE: oversized datagram"); }
                    reading = false;
                    resource.metrics.read.fetch_add(n as u64, Ordering::Relaxed);
                    let packet = data[..n].to_vec();
                    resource.emitter.send(if local_only {
                        Event::Packet(id, packet, source)
                    } else {
                        Event::Data(id, packet)
                    });
                }
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = cancelled(&mut cancel) => Err("EACCES: datagram capability revoked"),
        result = work => result,
    };
    if let Err(error) = result {
        resource.error = error.into();
    }
}
