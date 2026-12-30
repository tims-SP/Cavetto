//! A handle's event-loop reference is independent of its resource quota.
//! The transport owns the reference and the JS-facing socket only borrows it.
use super::{Arc, AtomicBool, Metrics, NodeIo, Ordering, SocketLease, TcpStream, Value};

pub(crate) struct NetworkRef {
    pub(super) metrics: Arc<Metrics>,
    active: AtomicBool,
}

impl NetworkRef {
    pub(crate) fn new(metrics: &Arc<Metrics>) -> Self {
        metrics.referenced_network.fetch_add(1, Ordering::AcqRel);
        Self {
            metrics: metrics.clone(),
            active: AtomicBool::new(true),
        }
    }
    pub(crate) fn set(&self, active: bool) {
        if active != self.active.swap(active, Ordering::AcqRel) {
            if active {
                self.metrics
                    .referenced_network
                    .fetch_add(1, Ordering::AcqRel);
            } else {
                self.metrics
                    .referenced_network
                    .fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}
impl Drop for NetworkRef {
    fn drop(&mut self) {
        self.set(false);
    }
}

impl SocketLease {
    // Duplicate the handle, not the connection. Synchronous options must
    // take effect before JS resumes, without blocking on the Tokio task.
    pub(crate) fn attach(&self, stream: &TcpStream) {
        if let Ok(socket) = socket2::SockRef::from(stream).try_clone() {
            let _ = self.tcp.set(socket);
        }
    }
}

impl NodeIo {
    pub(crate) fn socket_option(
        &self,
        id: u64,
        option: &str,
        value: &Value,
    ) -> Result<Value, String> {
        let Some(lease) = self.valid(id).and_then(|s| s.lease.upgrade()) else {
            return Ok(Value::Null);
        };
        if option == "ref" {
            lease
                .reference
                .set(value.as_bool().ok_or("EINVAL: socket ref")?);
            return Ok(Value::Null);
        }
        let Some(socket) = lease.tcp.get() else {
            return Ok(Value::Null);
        };
        let err = |e: std::io::Error| format!("EIO: socket {option}: {e}");
        match option {
            "reset" => socket
                .set_linger(Some(std::time::Duration::ZERO))
                .map_err(err)?,
            "nodelay" => socket
                .set_tcp_nodelay(value.as_bool().ok_or("EINVAL: nodelay")?)
                .map_err(err)?,
            "keepalive" => {
                let enabled = value[0].as_bool().ok_or("EINVAL: keepalive")?;
                socket.set_keepalive(enabled).map_err(err)?;
                if enabled {
                    let delay = value[1].as_u64().filter(|&n| n >= 1000);
                    #[cfg(target_os = "linux")]
                    let delay = delay.filter(|&n| n / 1000 <= 32767);
                    let mut config = socket2::TcpKeepalive::new();
                    if let Some(delay) = delay {
                        config = config.with_time(std::time::Duration::from_secs(delay / 1000));
                    }
                    let apply = delay.is_some();
                    #[cfg(target_os = "linux")]
                    let apply = {
                        let interval = value[2].as_u64()
                            .filter(|&n| (1..=32767).contains(&(n / 1000)));
                        let count = value[3].as_u64()
                            .filter(|&n| (1..=127).contains(&n));
                        if let Some(interval) = interval {
                            config = config.with_interval(std::time::Duration::from_secs(interval / 1000));
                        }
                        if let Some(count) = count {
                            config = config.with_retries(count as u32);
                        }
                        apply || interval.is_some() || count.is_some()
                    };
                    if apply {
                        socket.set_tcp_keepalive(&config).map_err(err)?;
                    }
                }
            }
            "tos" => {
                let tos = if value.is_null() {
                    None
                } else {
                    Some(value.as_u64().filter(|&n| n <= 255).ok_or("EINVAL: tos")? as u32)
                };
                let level = if socket.local_addr().map_err(err)?.is_ipv4() {
                    if let Some(n) = tos {
                        socket.set_tos_v4(n).map_err(err)?;
                    }
                    socket.tos_v4().map_err(err)?
                } else {
                    #[cfg(any(
                        target_os = "linux",
                        target_os = "macos",
                        target_os = "android",
                        target_os = "freebsd"
                    ))]
                    {
                        if let Some(n) = tos {
                            socket.set_tclass_v6(n).map_err(err)?;
                        }
                        socket.tclass_v6().map_err(err)?
                    }
                    #[cfg(not(any(
                        target_os = "linux",
                        target_os = "macos",
                        target_os = "android",
                        target_os = "freebsd"
                    )))]
                    return Err("ENOTSUP: IPv6 traffic class".into());
                };
                return Ok(Value::from(level));
            }
            _ => return Err("EINVAL: socket option".into()),
        }
        Ok(Value::Null)
    }
}
