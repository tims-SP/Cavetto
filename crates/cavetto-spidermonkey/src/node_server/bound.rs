//! A reservation is a real bound descriptor, owned by one NodeServer until
//! adopted. JS receives a generation-local key, never authority to adopt an fd.
use super::{cancelled, id, ListenerGrant, NodeServer, LISTEN_CAPABILITY};
use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, SocketAddr};

use std::sync::{Arc, Mutex};
use tokio::sync::watch;

// An idle reservation has no transport task to observe revocation. Drop its
// descriptor on the reactor even when JS is not taking another turn.
pub(super) struct Held<T> {
    value: Arc<Mutex<Option<T>>>,
    grant: Arc<ListenerGrant>,
    watcher: tokio::task::JoinHandle<()>,
}
impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        self.watcher.abort();
    }
}
impl<T> Held<T> {
    pub(super) fn take(self) -> Result<T, String> {
        if !self.grant.valid() {
            return Err("EACCES: revoked reservation".into());
        }
        self.value
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| "EBADF: expired reservation".to_owned())
    }
}

pub(crate) struct TcpBinding {
    pub socket: Socket,
    pub scope: SocketAddr,
    pub local: SocketAddr,
    pub reuse: bool,
}

pub(super) fn descriptor(socket: &Socket) -> i64 {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        i64::from(socket.as_raw_fd())
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        -1
    }
}

fn bind_error(e: std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match e.kind() {
        AddrInUse => "EADDRINUSE: address in use",
        AddrNotAvailable => "EADDRNOTAVAIL: address not available",
        PermissionDenied => "EACCES: bind denied",
        _ => "EINVAL: socket bind",
    }
}

impl NodeServer {
    pub(super) fn hold<T: Send + 'static>(&self, value: T, grant: Arc<ListenerGrant>) -> Held<T> {
        let value = Arc::new(Mutex::new(Some(value)));
        let weak = Arc::downgrade(&value);
        let mut cancel = grant.cancel.subscribe();
        let watcher = self.runtime.spawn(async move {
            cancelled(&mut cancel).await;
            if let Some(value) = weak.upgrade() {
                value.lock().unwrap_or_else(|e| e.into_inner()).take();
            }
        });
        Held {
            value,
            grant,
            watcher,
        }
    }

    pub(super) fn tcp_grant(
        &self,
        scope: String,
        validation: u64,
        kind: &str,
    ) -> Result<Arc<ListenerGrant>, String> {
        let (cancel, _) = watch::channel(false);
        let signal = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                LISTEN_CAPABILITY,
                &self.ctx.generation_id,
                &scope,
                kind,
                Arc::new(move || {
                    signal.send_replace(true);
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(ListenerGrant {
            validation: validation.into(),
            stop_accepting: watch::channel(false).0,
            permissions: self.permissions.clone(),
            handle,
            generation: self.ctx.generation_id.clone(),
            scope,
            cancel,
        }))
    }

    pub(crate) fn bind_tcp(
        &mut self,
        host: &str,
        port: u16,
        ipv6_only: bool,
        reuse: bool,
    ) -> Result<Value, String> {
        let given = host
            .parse::<IpAddr>()
            .map_err(|_| "EINVAL: numeric bind address")?;
        // A wildcard in this runtime denotes the whole authorized loopback family.
        let ip = match given {
            IpAddr::V4(a) if a.is_unspecified() => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            IpAddr::V6(a) if a.is_unspecified() => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
            a if a.is_loopback() => a,
            _ => return Err("EADDRNOTAVAIL: unavailable bind address".into()),
        };
        let addr = SocketAddr::new(ip, port);
        let scope = if self.paired_ipv6(addr) {
            SocketAddr::new(ip, 0)
        } else {
            self.endpoint
                .filter(|e| e.ip() == ip)
                .ok_or("EACCES: bind address not granted")?
        };
        if !self.can_bind(scope) {
            return Err("EACCES: bind permission revoked".into());
        }
        let mut existing = false;
        for held in self.reserved.values() {
            let slot = held.value.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(b) = slot.as_ref().filter(|b| b.local == addr) {
                if !(b.reuse && reuse) {
                    return Err("EADDRINUSE: port already reserved".into());
                }
                existing = true;
            }
        }
        if port != 0 && self.own_listener(addr).is_some() && !reuse {
            return Err("EADDRINUSE: listener in use".into());
        }
        // A port-zero grant is not permission to reserve arbitrary ports.
        // It permits sharing a live reservation or rebinding a released one.
        if addr != scope && !(scope.port() == 0 && (existing || self.released.contains(&addr))) {
            return Err("EACCES: bind port not granted".into());
        }
        if self.reserved.len() >= self.listener_limit {
            return Err("EMFILE: socket reservation budget".into());
        }
        let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))
            .map_err(bind_error)?;
        if ip.is_ipv6() {
            socket.set_only_v6(ipv6_only).map_err(bind_error)?;
        }
        if reuse {
            #[cfg(target_os = "linux")]
            socket.set_reuse_port(true).map_err(bind_error)?;
            #[cfg(not(target_os = "linux"))]
            return Err("ENOTSUP: port reuse".into());
        }
        socket.bind(&addr.into()).map_err(bind_error)?;
        socket.set_nonblocking(true).map_err(bind_error)?;
        let local = socket
            .local_addr()
            .map_err(bind_error)?
            .as_socket()
            .ok_or("EINVAL: bound TCP address")?;
        self.released.retain(|a| *a != local);
        let key = id();
        let fd = descriptor(&socket);
        let grant = self.tcp_grant(scope.to_string(), 0, "tcp.bound")?;
        let binding = self.hold(
            TcpBinding {
                socket,
                local,
                scope,
                reuse,
            },
            grant,
        );
        self.reserved.insert(key, binding);
        Ok(
            json!({"id":key,"fd":fd,"address":{"address":given.to_string(),"port":local.port(),"family":if local.is_ipv4(){"IPv4"}else{"IPv6"}}}),
        )
    }
    fn can_bind(&self, scope: SocketAddr) -> bool {
        self.permissions
            .evaluate(
                &self.ctx,
                LISTEN_CAPABILITY,
                Some(&scope.to_string()),
                None,
                false,
            )
            .allowed
    }
    pub(crate) fn take_tcp(&mut self, key: u64) -> Result<TcpBinding, String> {
        self.reserved
            .remove(&key)
            .ok_or("EBADF: bound TCP socket")?
            .take()
    }
    pub(crate) fn release_bound(&mut self, key: u64) {
        if let Some(b) = self.reserved.remove(&key).and_then(|held| held.take().ok()) {
            if self.released.len() >= self.listener_limit {
                self.released.pop_front();
            }
            self.released.push_back(b.local);
        }
        #[cfg(target_os = "linux")]
        self.unix_reserved.remove(&key);
    }
    pub(super) fn prune_reservations(&mut self) {
        self.reserved.retain(|_, b| b.grant.valid());
        #[cfg(target_os = "linux")]
        self.unix_reserved.retain(|_, b| b.grant.valid());
    }
}
