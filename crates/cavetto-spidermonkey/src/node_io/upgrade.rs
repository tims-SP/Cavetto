// Spec: docs/specs/node-compat.md
use super::*;

pub(super) enum Upgrade {
    Client(String, Option<Arc<rustls::ClientConfig>>),
    Server(tokio_rustls::TlsAcceptor),
}

impl Upgrade {
    pub(super) async fn apply(
        self,
        stream: Stream,
        resource: &Resource,
    ) -> Result<(Stream, Value), String> {
        match self {
            Upgrade::Client(name, config) => {
                let Stream::Tcp(tcp) = stream else {
                    return Err("already encrypted".into());
                };
                let tcp = trace::Transport::outgoing(tcp, resource);
                let stream = handshake(tcp, config, name).await?;
                let info = stream.tls_info();
                Ok((stream, info))
            }
            Upgrade::Server(acceptor) => {
                let Stream::Accepted(accepted) = stream else {
                    return Err("EINVAL: server upgrade requires accepted socket".into());
                };
                let tcp = accepted
                    .into_any()
                    .downcast::<TcpStream>()
                    .map_err(|_| "EINVAL: server upgrade requires TCP socket".to_string())?;
                let tcp = trace::Transport::outgoing(*tcp, resource);
                let tls = tokio::time::timeout(Duration::from_secs(5), acceptor.accept(tcp))
                    .await
                    .map_err(|_| "TLS timeout".to_string())?
                    .map_err(|e| e.to_string())?;
                let mut info = json!({
                    "server": true,
                    "servername": tls.get_ref().1.server_name(),
                });
                describe_tls(&mut info, tls.get_ref().1);
                finished::describe(&mut info);
                Ok((Stream::Accepted(Box::new(tls)), info))
            }
        }
    }
}

impl NodeIo {
    // Only before the first read. Never reinterpret buffered application
    // bytes as a handshake or move the connection to another authority.
    pub(in super::super) fn accept_tls(
        &mut self,
        id: u64,
        acceptor: tokio_rustls::TlsAcceptor,
        trace: bool,
    ) -> Result<(), String> {
        let socket = self.valid(id).ok_or("EACCES: socket not live")?;
        if socket.read_credit || self.read_data.contains_key(&id) {
            return Err("EBUSY: TCP reader already active".into());
        }
        let lease = socket
            .lease
            .upgrade()
            .ok_or("EINVAL: expected TCP socket")?;
        let permit = socket
            .tx
            .try_reserve()
            .map_err(|_| "ENOBUFS: socket command queue")?;
        lease.trace.store(trace, Ordering::Relaxed);
        permit.send(Command::Upgrade(Upgrade::Server(acceptor)));
        Ok(())
    }
}
