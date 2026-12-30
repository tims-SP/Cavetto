//! Preserve RFC 7541 never-indexed flags that h2 0.4 drops on receive.
//! Observe decrypted HEADERS in parallel with h2. Only h2 accepts messages
//! and supplies header values. Never retain bodies or expose observer values.
use hyper::header::{HeaderName, HeaderValue, AUTHORIZATION, COOKIE};
use simoom_hpack::{decode_integer, Decoder, DEFAULT_TABLE_SIZE};
use std::{
    collections::VecDeque,
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

mod order;
pub(crate) mod ping;
pub(crate) mod settings;
const LIST_LIMIT: usize = 32768;
const END_HEADERS: u8 = 4;

pub(crate) fn mark(name: &HeaderName, value: &mut HeaderValue, explicit: bool) {
    // nghttp2 treats short cookie fields and credentials as never-indexed.
    value.set_sensitive(explicit || name == AUTHORIZATION || (name == COOKIE && value.len() < 20));
}

#[derive(Clone, Default)]
pub(crate) struct Marks(Arc<Mutex<VecDeque<Block>>>, order::Plans);

struct Block {
    stream: u32,
    kind: Kind,
    ended: bool,
    names: Vec<String>,
    order: Vec<String>,
}

#[derive(PartialEq, Eq, Copy, Clone)]
pub(crate) enum Kind {
    Request,
    Response(u16),
    Trailers,
}

impl Marks {
    pub(crate) fn interim(&self, stream: u32) {
        self.1.interim(stream);
    }

    pub(crate) fn send(
        &self,
        stream: u32,
        order: &[String],
        fields: &hyper::HeaderMap,
        request: bool,
    ) {
        self.1.register(stream, order, fields, request);
    }

    pub(crate) fn ended(&self, stream: u32, kind: Kind) -> Option<bool> {
        let queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        queue
            .iter()
            .find(|b| b.stream == stream && b.kind == kind)
            .map(|b| b.ended)
    }
    pub(crate) fn order(&self, stream: u32, kind: Kind) -> Vec<String> {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        queue
            .iter_mut()
            .find(|b| b.stream == stream && b.kind == kind)
            .map(|b| std::mem::take(&mut b.order))
            .unwrap_or_default()
    }

    pub(crate) fn take(&self, stream: u32, kind: Kind, headers: &hyper::HeaderMap) -> Vec<String> {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(i) = queue
            .iter()
            .position(|b| b.stream == stream && b.kind == kind)
        else {
            return vec![];
        };
        let Some(mut block) = queue.remove(i) else {
            return vec![];
        };
        block.names.retain(|n| headers.contains_key(n));
        block.names
    }
}

// simoom supplies decoded names (including indexed and Huffman names) in
// wire order. Walk the representation prefixes once to align flags with
// those names, before any repeated fields have been grouped by HeaderMap.
fn next_flag(bytes: &[u8], pos: &mut usize) -> Option<bool> {
    loop {
        let first = *bytes.get(*pos)?;
        if first & 0x80 != 0 {
            decode_integer(bytes, pos, 7).ok()?;
            return Some(false);
        }
        if first & 0xe0 == 0x20 {
            decode_integer(bytes, pos, 5).ok()?;
            continue;
        }
        let prefix = if first & 0x40 != 0 { 6 } else { 4 };
        let literal = decode_integer(bytes, pos, prefix).ok()? == 0;
        for _ in 0..=usize::from(literal) {
            let n = decode_integer(bytes, pos, 7).ok()?;
            *pos = pos.checked_add(n)?;
            if *pos > bytes.len() {
                return None;
            }
        }
        return Some(first & 0xf0 == 0x10);
    }
}

struct Observer {
    decoder: Decoder,
    marks: Marks,
    skip: usize,
    frame: Vec<u8>,
    block: Vec<u8>,
    ended: bool,
    stream: u32,
}

fn id(data: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(..4)?.try_into().ok()?) & 0x7fff_ffff)
}

impl Observer {
    fn read(&mut self, mut src: &[u8]) -> Option<()> {
        while !src.is_empty() {
            if self.skip != 0 {
                let n = self.skip.min(src.len());
                self.skip -= n;
                src = &src[n..];
                continue;
            }
            if self.frame.len() < 9 {
                let n = (9 - self.frame.len()).min(src.len());
                self.frame.extend_from_slice(&src[..n]);
                src = &src[n..];
                if self.frame.len() < 9 {
                    break;
                }
            }
            let len = u32::from_be_bytes([0, self.frame[0], self.frame[1], self.frame[2]]) as usize;
            if !matches!(self.frame[3], 1 | 5 | 9) {
                self.skip = len;
                self.frame.clear();
                continue;
            }
            if len > LIST_LIMIT {
                return None;
            }
            let n = (9 + len - self.frame.len()).min(src.len());
            self.frame.extend_from_slice(&src[..n]);
            src = &src[n..];
            if self.frame.len() == 9 + len {
                self.fragment()?;
                self.frame.clear();
            }
        }
        Some(())
    }

    fn fragment(&mut self) -> Option<()> {
        let kind = self.frame[3];
        let flags = self.frame[4];
        let mut part = &self.frame[9..];
        if kind != 9 {
            self.ended = kind == 1 && flags & 1 != 0;
            if flags & 8 != 0 {
                let (&pad, rest) = part.split_first()?;
                part = rest.get(..rest.len().checked_sub(pad as usize)?)?;
            }
            if kind == 5 {
                self.stream = id(part)?;
                part = part.get(4..)?;
            } else {
                self.stream = id(&self.frame[5..])?;
                if flags & 32 != 0 {
                    part = part.get(5..)?;
                }
            }
        }
        if self.block.len() + part.len() > 2 * LIST_LIMIT {
            return None;
        }
        self.block.extend_from_slice(part);
        if flags & END_HEADERS == 0 {
            return Some(());
        }
        let bytes = self.block.as_slice();
        let mut pos = 0;
        let mut kind = Kind::Trailers;
        let mut names = Vec::new();
        let mut order = Vec::new();
        self.decoder
            .decode(bytes, &mut |name, value| {
                let flag = next_flag(bytes, &mut pos);
                if let Ok(key) = std::str::from_utf8(name) {
                    order.push(key.to_owned());
                }
                match name {
                    b":method" => kind = Kind::Request,
                    b":status" => {
                        if let Some(code) =
                            std::str::from_utf8(value).ok().and_then(|v| v.parse().ok())
                        {
                            kind = Kind::Response(code);
                        }
                    }
                    _ if flag == Some(true) => {
                        if let Ok(name) = std::str::from_utf8(name) {
                            names.push(name.to_owned());
                        }
                    }
                    _ => {}
                }
            })
            .ok()?;
        self.block.clear();
        // Dropped or reset streams may have no consumer.
        let mut queue = self.marks.0.lock().unwrap_or_else(|e| e.into_inner());
        if queue.len() == 128 {
            queue.pop_front();
        }
        queue.push_back(Block {
            stream: self.stream,
            ended: self.ended,
            kind,
            names,
            order,
        });
        Some(())
    }
}

pub(crate) struct Observed<I> {
    inner: I,
    observer: Option<Observer>,
    writer: order::Writer,
    settings: Option<settings::Exchange>,
}

pub(crate) fn observe<I>(inner: I, server: bool) -> (Observed<I>, Marks) {
    let marks = Marks::default();
    let observer = Observer {
        marks: marks.clone(),
        decoder: Decoder::new(DEFAULT_TABLE_SIZE, LIST_LIMIT),
        skip: if server { 24 } else { 0 },
        frame: vec![],
        block: vec![],
        ended: false,
        stream: 0,
    };
    (
        Observed {
            inner,
            observer: Some(observer),
            writer: order::Writer::new(marks.1.clone(), server),
            settings: None,
        },
        marks,
    )
}

impl<I> Observed<I> {
    pub(crate) fn on_control(
        &mut self,
        server: bool,
        notify: impl Fn(serde_json::Value) + Send + Sync + 'static,
    ) -> ping::Capture {
        let capture = ping::Capture::default();
        self.settings = Some(settings::Exchange::new(server, notify, capture.clone()));
        capture
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for Observed<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let n = buf.filled().len();
        std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, buf))?;
        if let Some(settings) = self.settings.as_mut() {
            settings.read(&buf.filled()[n..])?;
        }
        if let Some(observer) = self.observer.as_mut() {
            if observer.read(&buf.filled()[n..]).is_none() {
                // A failed decoder cannot resolve subsequent dynamic indices.
                self.observer = None;
            }
        }
        Poll::Ready(Ok(()))
    }
}
impl<I: AsyncWrite + Unpin> AsyncWrite for Observed<I> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        src: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let n = std::task::ready!(this.writer.write(&mut this.inner, cx, src))?;
        if let Some(settings) = &mut this.settings {
            settings.written(&src[..n]);
        }
        Poll::Ready(Ok(n))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        std::task::ready!(this.writer.drain(&mut this.inner, cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        std::task::ready!(this.writer.drain(&mut this.inner, cx))?;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests;
