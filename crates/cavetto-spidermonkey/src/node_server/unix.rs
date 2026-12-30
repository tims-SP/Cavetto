//! Linux filesystem sockets for an exact host-approved app-private path.
//! Spec: docs/specs/node-compat.md
use super::super::{
    node_io::{Acceptor, SocketLease},
    node_tasks::{ioerr, FS_CAPABILITY},
};
use super::{
    cancelled, id, Events, Listener, ListenerGrant, ListenerGuard, NodeServer, UNIX_LISTEN,
};
use cap_std::fs::{Dir, FileTypeExt, MetadataExt};
use serde_json::{json, Value};
use std::{
    os::fd::AsRawFd,
    path::Path,
    sync::{atomic::Ordering, Arc},
};
use tokio::{
    net::{UnixListener, UnixSocket},
    sync::watch,
};

pub(crate) struct Reservation {
    pub(crate) socket: UnixSocket,
    pub(crate) source: Source,
    pub(super) grant: Arc<ListenerGrant>,
}

pub(crate) struct Source {
    _file: Option<Binding>,
    grant: Arc<ListenerGrant>,
}

impl Source {
    pub(crate) async fn cancelled(&self) {
        cancelled(&mut self.grant.cancel.subscribe()).await
    }
}

pub(crate) struct Pin {
    socket: UnixListener,
    source: Source,
}

impl Pin {
    pub(crate) fn target(&self) -> String {
        match &self.source._file {
            Some(file) => format!("/proc/self/fd/{}", file.pin.as_raw_fd()),
            None => self.source.grant.scope.clone(),
        }
    }
}

struct Binding {
    pin: Arc<std::fs::File>,
    parent: Dir,
    leaf: String,
    identity: (u64, u64),
    file_handle: String,
    grant: Arc<ListenerGrant>,
}

impl Drop for Binding {
    fn drop(&mut self) {
        if let Ok(metadata) = self.parent.symlink_metadata(&self.leaf) {
            if metadata.file_type().is_socket() && (metadata.dev(), metadata.ino()) == self.identity
            {
                if let Err(err) = self.parent.remove_file(&self.leaf) {
                    if err.kind() != std::io::ErrorKind::NotFound {
                        eprintln!("Unix socket cleanup failed: {err}");
                    }
                }
            }
        }
        self.grant
            .permissions
            .release_generation_handle(&self.file_handle, &self.grant.generation);
    }
}

impl NodeServer {
    pub(crate) fn own_unix(&self, path: &str, parent: Option<Dir>) -> Result<Arc<Pin>, String> {
        use std::os::unix::fs::MetadataExt as _;
        let fd = self
            .listeners
            .values()
            .find_map(|entry| {
                if entry.grant.scope != path
                    || !entry.grant.valid()
                    || *entry.grant.stop_accepting.borrow()
                {
                    return None;
                }
                entry.unix.as_ref()?.upgrade()
            })
            .ok_or("EACCES: not an owned Unix listener")?;
        let Some(file) = &fd.source._file else {
            return Ok(fd);
        };
        let parent = parent.ok_or("EINVAL: Unix socket parent")?;
        let leaf = Path::new(path).file_name().ok_or("EINVAL: socket name")?;
        let current = parent.symlink_metadata(leaf).map_err(ioerr)?;
        let pinned = file.pin.metadata().map_err(ioerr)?;
        if (current.dev(), current.ino()) != (pinned.dev(), pinned.ino()) {
            return Err("EACCES: Unix socket path changed".into());
        }
        Ok(fd)
    }

    pub(crate) fn reserve_unix(
        &mut self,
        path: &str,
        parent: Option<Dir>,
    ) -> Result<Value, String> {
        if self.unix_reserved.len() >= self.listener_limit {
            return Err("EMFILE: Unix socket reservation budget".into());
        }
        let reservation = self.bind_unix(path, parent)?;
        let key = id();
        let fd = reservation.socket.as_raw_fd();
        let grant = reservation.grant.clone();
        self.unix_reserved
            .insert(key, self.hold(reservation, grant));
        Ok(json!({"id":key,"fd":fd,"address":path}))
    }

    pub(crate) fn take_unix(&mut self, key: u64) -> Result<Reservation, String> {
        self.unix_reserved
            .remove(&key)
            .ok_or("EBADF: Unix socket reservation")?
            .take()
    }

    fn bind_unix(&self, path: &str, parent: Option<Dir>) -> Result<Reservation, String> {
        let (cancel, _) = watch::channel(false);
        let signal = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                UNIX_LISTEN,
                &self.ctx.generation_id,
                path,
                "unix.listener",
                Arc::new(move || {
                    signal.send_replace(true);
                }),
            )
            .map_err(|_| "EACCES: Unix listener denied")?;
        let grant = Arc::new(ListenerGrant {
            validation: Default::default(),
            stop_accepting: watch::channel(false).0,
            permissions: self.permissions.clone(),
            handle,
            generation: self.ctx.generation_id.clone(),
            scope: path.to_owned(),
            cancel,
        });
        let socket = UnixSocket::new_stream().map_err(ioerr)?;
        let bind = |address: &str| {
            socket.bind(address).map_err(|e| match e.kind() {
                std::io::ErrorKind::AddrInUse => "EADDRINUSE: Unix socket in use".to_owned(),
                _ => ioerr(e),
            })
        };
        let Some(parent) = parent else {
            if !path.starts_with('\0') {
                return Err("EINVAL: missing socket parent".into());
            }
            bind(path)?;
            return Ok(Reservation {
                socket,
                source: Source {
                    _file: None,
                    grant: grant.clone(),
                },
                grant,
            });
        };
        let leaf = Path::new(path)
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("EINVAL: socket name")?;
        // Pin the resolved directory. Only the final filename enters bind(2).
        let address = format!("/proc/self/fd/{}/{}", parent.as_raw_fd(), leaf);
        bind(&address)?;
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, OpenOptionsExt};
        let pin = Arc::new(
            std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
                .open(&address)
                .map_err(ioerr)?,
        );
        let metadata = pin.metadata().map_err(ioerr)?;
        if !metadata.file_type().is_socket() {
            return Err("EIO: socket path replaced".into());
        }
        let signal = grant.cancel.clone();
        let file_handle = self.permissions.register_session_handle(
            FS_CAPABILITY,
            &grant.generation,
            "unix.path",
            Arc::new(move || {
                signal.send_replace(true);
            }),
        );
        let mut binding = Binding {
            pin,
            parent,
            leaf: leaf.into(),
            identity: (metadata.dev(), metadata.ino()),
            file_handle: String::new(),
            grant: grant.clone(),
        };
        binding.file_handle = file_handle.map_err(|_| "EACCES: socket storage denied")?;
        if !grant.valid() {
            return Err("EACCES: listener revoked".into());
        }
        Ok(Reservation {
            socket,
            source: Source {
                _file: Some(binding),
                grant: grant.clone(),
            },
            grant,
        })
    }

    pub(crate) fn listen_unix(
        &mut self,
        path: &str,
        parent: Option<Dir>,
        reservation: Option<u64>,
        acceptor: Option<Acceptor>,
        encrypted: bool,
        deadline: u64,
        validation: u64,
    ) -> Result<Value, String> {
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("EIO: event queue failed".into());
        }
        if self
            .listeners
            .values()
            .any(|entry| entry.tcp.is_none() && entry.grant.scope == path)
        {
            return Err("EADDRINUSE: Unix socket already bound".into());
        }
        if self.listeners.len() >= self.listener_limit {
            return Err("EMFILE: listener budget".into());
        }
        let tls = self.accept_tls(encrypted, acceptor.is_some(), false)?;
        let bound = match reservation {
            Some(key) => self.take_unix(key)?,
            None => self.bind_unix(path, parent)?,
        };
        if bound.grant.scope != path {
            return Err("EINVAL: Unix bound path mismatch".into());
        }
        let grant = bound.grant;
        grant.validation.set(validation).map_err(|_| "EINVAL: Unix listener already configured")?;
        let socket = {
            let _enter = self.runtime.enter();
            bound
                .socket
                .listen(super::MAX_SOCKETS as u32)
                .map_err(ioerr)?
        };
        let binding = Arc::new(Pin {
            socket,
            source: bound.source,
        });
        let sid = id();
        let reference = Arc::new(super::NetworkRef::new(&self.metrics));
        self.listeners.insert(
            sid,
            Listener {
                reference: Arc::downgrade(&reference),
                tcp: None,
                unix: Some(Arc::downgrade(&binding)),
                grant: grant.clone(),
                resolver: None,
                tickets: None,
            },
        );
        self.metrics.active_listeners.fetch_add(1, Ordering::AcqRel);
        let guard = ListenerGuard {
            _reference: reference,
            metrics: self.metrics.clone(),
            events: self.events.clone(),
            listener: sid,
            grant,
        };
        let timeout = if deadline == 0 {
            super::IO_TIMEOUT
        } else {
            super::IO_TIMEOUT.min(std::time::Duration::from_millis(deadline))
        };
        self.runtime
            .spawn(serve_unix(binding, Arc::new(guard), acceptor, tls, timeout));
        Ok(json!({"id":sid,"path":path}))
    }
}

async fn serve_unix(
    binding: Arc<Pin>,
    guard: Arc<ListenerGuard>,
    acceptor: Option<Acceptor>,
    tls: Option<tokio_rustls::TlsAcceptor>,
    timeout: std::time::Duration,
) {
    let grant = &guard.grant;
    let mut stop = grant.stop_accepting.subscribe();
    let mut cancel = grant.cancel.subscribe();
    let Events { overflow, .. } = &guard.events;
    let mut overflow = overflow.subscribe();
    loop {
        let next = tokio::select! {
            biased;
            _=cancelled(&mut stop)=>break,
            _=cancelled(&mut cancel)=>break,
            _=cancelled(&mut overflow)=>break,
            item=binding.socket.accept()=>item,
        };
        let Ok((stream, _)) = next else { break };
        if !grant.valid() {
            break;
        }
        let Ok(lease) = SocketLease::admit(&guard.metrics) else {
            continue;
        };
        guard
            .metrics
            .accepted_sockets
            .fetch_add(1, Ordering::Relaxed);
        let sid = guard.listener;
        let acceptor = acceptor.clone().map(|raw| (raw, guard.clone()));
        let grant = grant.clone();
        let tls = tls.clone();
        let metrics = guard.metrics.clone();
        let events = guard.events.clone();
        let accepted = if tls.is_none() && acceptor.is_none() {
            super::register_http(&events, &grant, sid, None, None, false, None, timeout)
        } else {
            None
        };
        tokio::spawn(async move {
            if !grant.valid() {
                return;
            }
            if let Some(tls) = tls {
                let mut cancel = grant.cancel.subscribe();
                let (stream, finished) = tokio::select! {
                    biased;
                    _=cancelled(&mut cancel)=>return,
                    result=tokio::time::timeout(std::time::Duration::from_secs(5),
                        super::super::node_io::finished::measure(tls.accept(stream)))=>{
                        let Ok((Ok(stream), finished))=result else{return};
                        (stream, finished)
                    }
                };
                metrics.tls_handshakes.fetch_add(1, Ordering::Relaxed);
                if !grant.valid() {
                    return;
                }
                let name = stream.get_ref().1.server_name().map(str::to_owned);
                if let Some((raw, guard)) = acceptor {
                    let mut info =
                        json!({"server":sid,"path":grant.scope,"encrypted":true,"servername":name});
                    super::super::node_io::describe_tls(&mut info, stream.get_ref().1);
                    finished.publish(&mut info);
                    raw.serve(guard, id(), stream, UNIX_LISTEN, &grant.scope, lease, info)
                        .await;
                } else {
                    let accepted = super::register_http(&events, &grant, sid, None, None, true, name, timeout);
                    super::serve(
                        stream, None, sid, None, None, true, accepted, grant, events, metrics, lease,
                    )
                    .await;
                }
            } else if let Some((raw, guard)) = acceptor {
                let info = json!({"server":sid,"path":grant.scope});
                raw.serve(guard, id(), stream, UNIX_LISTEN, &grant.scope, lease, info)
                    .await;
            } else {
                super::serve(
                    stream, None, sid, None, None, false, accepted, grant, events, metrics, lease,
                )
                .await;
            }
        });
    }
    drop(binding);
    drop(guard);
}
