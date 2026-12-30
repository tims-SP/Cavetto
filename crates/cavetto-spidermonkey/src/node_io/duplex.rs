//! Bounded transport for application-supplied JS Duplex streams. No network
//! socket or network capability is created here. The JS write callback
//! acknowledges one outstanding buffer, including during flush/shutdown.
use super::super::node_server::FlushQueue;
use super::*;
use std::{future::Future, io::ErrorKind};
use tokio::sync::oneshot;

const BLOCK: usize = 16 * 1024;

pub(super) struct Session {
    pub(super) client: Option<mpsc::Sender<Command>>,
    server: Option<mpsc::Sender<crate::node_hpack::settings::Change>>,
    input: mpsc::Sender<Option<Vec<u8>>>,
    ack: Option<oneshot::Sender<()>>,
    cancel: watch::Sender<bool>,
    stop: watch::Sender<bool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.send_replace(true);
    }
}

impl Session {
    pub(super) fn feed(&self, bytes: &[u8]) -> bool {
        !bytes.is_empty()
            && bytes.len() <= BLOCK
            && self.input.try_send(Some(bytes.to_vec())).is_ok()
    }
}

struct Wire {
    flush: FlushQueue,
    id: u64,
    emitter: Emitter,
    input: mpsc::Receiver<Option<Vec<u8>>>,
    current: bytes::Bytes,
    eof: bool,
    ack: Option<oneshot::Receiver<()>>,
}

impl AsyncRead for Wire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<IoResult<()>> {
        if self.eof || buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if self.current.is_empty() {
            let Some(Some(bytes)) = std::task::ready!(self.input.poll_recv(cx)) else {
                self.eof = true;
                return Poll::Ready(Ok(()));
            };
            self.current = bytes.into();
        }
        let n = buf.remaining().min(self.current.len());
        buf.put_slice(&self.current.split_to(n));
        if self.current.is_empty() {
            self.emitter.send(Event::Consumed(self.id));
        }
        Poll::Ready(Ok(()))
    }
}

impl Wire {
    fn acknowledged(&mut self, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        if let Some(rx) = self.ack.as_mut() {
            let result = std::task::ready!(Pin::new(rx).poll(cx));
            self.ack = None;
            if result.is_err() {
                return Poll::Ready(Err(ErrorKind::BrokenPipe.into()));
            }
        }
        Poll::Ready(Ok(()))
    }
}
impl AsyncWrite for Wire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<IoResult<usize>> {
        std::task::ready!(self.acknowledged(cx))?;
        let n = bytes.len().min(BLOCK);
        if n != 0 {
            let (tx, rx) = oneshot::channel();
            self.ack = Some(rx);
            self.emitter
                .send(Event::Wire(self.id, bytes[..n].to_vec(), tx));
        }
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        std::task::ready!(self.acknowledged(cx))?;
        self.flush.complete();
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        self.poll_flush(cx)
    }
}

impl NodeIo {
    pub fn open_duplex(
        &mut self,
        server: Option<&super::super::node_server::NodeServer>,
        encrypted: bool,
        h2_options: &Value,
    ) -> Result<u64, String> {
        if self.duplex.len() >= 32 {
            return Err("ENOBUFS: HTTP/2 duplex session budget".into());
        }
        let settings = crate::node_hpack::settings::Settings::decode(h2_options, server.is_some())?;
        let id = self.next;
        self.next += 1;
        let (input, rx) = mpsc::channel(2); // one block and optional EOF
        let (cancel, mut cancelled_rx) = watch::channel(false);
        let stop = watch::channel(false).0;
        let emitter = self.emitter.clone();
        let flush = FlushQueue::default();
        let wire = Wire {
            flush: flush.clone(),
            id,
            emitter: emitter.clone(),
            input: rx,
            current: bytes::Bytes::new(),
            eof: false,
            ack: None,
        };
        let (client, server) = if let Some(server) = server {
            let (tx, changes) = mpsc::channel(16);
            let serve =
                server.serve_duplex(wire, id, encrypted, cancel.clone(), stop.clone(), flush, settings, changes);
            self.runtime.spawn(async move {
                serve.await;
                emitter.send(Event::DuplexClosed(id, String::new()));
            });
            (None, Some(tx))
        } else {
            let (tx, mut commands) = mpsc::channel(32);
            self.runtime.spawn(async move {
                let stream = Stream::Accepted(Box::new(wire));
                let error = tokio::select! {
                    _ = cancelled(&mut cancelled_rx) => return,
                    result = http2::drive(id, &emitter, stream, &mut commands, settings) =>
                        result.err().map(|e| e.to_string()).unwrap_or_default(),
                };
                emitter.send(Event::DuplexClosed(id, error));
            });
            (Some(tx), None)
        };
        self.duplex.insert(
            id,
            Session {
                client,
                server,
                input,
                ack: None,
                cancel,
                stop,
            },
        );
        Ok(id)
    }

    pub fn duplex_update(&self, id: u64, change: crate::node_hpack::settings::Change) -> Result<(), String> {
        self.duplex.get(&id)
            .and_then(|session| session.server.as_ref())
            .ok_or("ERR_HTTP2_INVALID_SESSION: no supplied server")?
            .try_send(change)
            .map_err(|_| "ENOBUFS: HTTP/2 session unavailable".into())
    }

    pub fn duplex_control(&mut self, id: u64, action: &str) -> bool {
        let Some(session) = self.duplex.get_mut(&id) else {
            return false;
        };
        match action {
            "ack" => session.ack.take().is_some_and(|ack| ack.send(()).is_ok()),
            "end" => session.input.try_send(None).is_ok(),
            "stop" => {
                session.stop.send_replace(true);
                true
            }
            "close" => {
                self.duplex.remove(&id);
                self.read_data.remove(&id);
                true
            }
            _ => false,
        }
    }

    pub(super) fn wire_output(
        &mut self,
        id: u64,
        bytes: Vec<u8>,
        ack: oneshot::Sender<()>,
        out: &mut Vec<Value>,
    ) {
        if let Some(session) = self.duplex.get_mut(&id) {
            session.ack = Some(ack);
            out.push(json!(["wire", id, bytes.len()]));
            self.read_data.insert(id, bytes);
        }
    }
}
