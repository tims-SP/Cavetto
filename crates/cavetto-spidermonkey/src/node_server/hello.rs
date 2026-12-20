// Spec: docs/specs/node-compat.md
//! Pause only raw TLS listeners that request application ALPN selection.
//! The runtime sees names and an opaque id, never signing material. Rustls
//! continues processing the original ClientHello on the accepting task.
use super::super::node_io::trace::Transport;
use super::{contexts, id, Event, Events};
use rustls::sign::CertifiedKey;
use serde_json::json;
use std::{io, sync::Arc};
use tokio::{net::TcpStream, sync::oneshot};
use tokio_rustls::{server::TlsStream, LazyConfigAcceptor, TlsAcceptor};

pub(super) struct Choice {
    pub index: usize,
    pub identity: Option<Arc<CertifiedKey>>,
}

pub(super) type Reply = oneshot::Sender<Choice>;

pub(super) async fn accept(
    tls: TlsAcceptor,
    stream: Transport<TcpStream>,
    events: &Events,
    server: u64,
    token: &mut Option<u64>,
) -> io::Result<TlsStream<Transport<TcpStream>>> {
    let start = LazyConfigAcceptor::new(Default::default(), stream).await?;
    let hello = start.client_hello();
    let Some(protocols) = hello.alpn() else {
        return start.into_stream(tls.config().clone()).await;
    };
    let names: Vec<&[u8]> = protocols.collect();
    let labels: Vec<String> = names
        .iter()
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let request = id();
    let (tx, rx) = oneshot::channel();
    let message = json!({"token":request, "servername":hello.server_name(), "protocols":labels});
    events
        .send(Event::ClientHello(server, request, message, tx))
        .map_err(|_| io::Error::other("TLS listener unavailable"))?;
    *token = Some(request);
    let choice = rx
        .await
        .map_err(|_| io::Error::other("ALPN selection rejected"))?;
    let offered = names
        .get(choice.index)
        .ok_or_else(|| io::Error::other("ALPN selection out of range"))?;
    let mut config = tls.config().as_ref().clone();
    config.alpn_protocols = vec![offered.to_vec()];
    if let Some(identity) = choice.identity {
        // Never mutate the listener's shared resolver or resume across identities.
        let resolver = contexts::Resolver::new(config.cert_resolver.clone());
        resolver.set(None, identity).map_err(io::Error::other)?;
        config.cert_resolver = Arc::new(resolver);
        config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        config.send_tls13_tickets = 0;
        config.ticketer = Arc::new(super::tickets::Switch::disabled());
    }
    start.into_stream(Arc::new(config)).await
}
