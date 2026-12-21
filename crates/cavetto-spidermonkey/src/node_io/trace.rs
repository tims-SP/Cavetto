// Spec: docs/specs/node-compat.md
//! Observe only bytes that crossed the transport boundary, before decryption.
//! Keep framing while disabled, so late enableTrace starts at a record boundary.
use super::{records::Records, Acceptor, Emitter, Event, Resource, SocketLease};
use std::{
    io,
    pin::Pin,
    sync::{atomic::Ordering, Arc, Weak},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

struct Sink {
    lease: Weak<SocketLease>,
    emitter: Emitter,
}
impl Sink {
    fn observe(&self, records: &mut Records, bytes: &[u8], direction: &'static str) {
        let enabled = self
            .lease
            .upgrade()
            .is_some_and(|s| s.trace.load(Ordering::Relaxed));
        records.feed(bytes, |kind, version, len, hello| {
            if !enabled || self.emitter.tx.capacity() <= super::MAX_EVENTS / 2 {
                return;
            }
            let mut line = format!(
                "{direction} TLS Record\n  Version = 0x{version:04x}, Content Type = {kind}, Length = {len}\n"
            );
            if let Some(name) = hello {
                line.push_str("  ");
                line.push_str(name);
                line.push('\n');
            }
            // Leave room in the shared queue for application traffic.
            if self.emitter.tx.try_send(Event::TlsTrace(line)).is_ok() {
                self.emitter.wake.notify();
            }
        });
    }
}
pub(crate) struct Transport<T> {
    inner: T,
    sink: Option<Sink>,
    input: Records,
    output: Records,
}
impl<T> Transport<T> {
    pub(crate) fn incoming(
        inner: T,
        raw: Option<&Acceptor>,
        lease: &Arc<SocketLease>,
        enabled: bool,
    ) -> Self {
        lease.trace.store(enabled, Ordering::Relaxed);
        let sink = raw.map(|raw| Sink {
            lease: Arc::downgrade(lease),
            emitter: raw.emitter.clone(),
        });
        Self {
            inner,
            sink,
            input: Records::default(),
            output: Records::default(),
        }
    }
    pub(super) fn outgoing(inner: T, resource: &Resource) -> Self {
        let sink = resource.lease.as_ref().map(|lease| Sink {
            lease: Arc::downgrade(lease),
            emitter: resource.emitter.clone(),
        });
        Self {
            inner,
            sink,
            input: Records::default(),
            output: Records::default(),
        }
    }
}
impl<T: AsyncRead + Unpin> AsyncRead for Transport<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        let used = buf.filled().len();
        let result = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &result {
            super::client_tickets::records(&buf.filled()[used..]);
        }
        if let (Poll::Ready(Ok(())), Some(sink)) = (&result, &this.sink) {
            sink.observe(&mut this.input, &buf.filled()[used..], "Received");
        }
        result
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for Transport<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let result = Pin::new(&mut this.inner).poll_write(cx, bytes);
        if let (Poll::Ready(Ok(n)), Some(sink)) = (&result, &this.sink) {
            sink.observe(&mut this.output, &bytes[..*n], "Sent");
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
