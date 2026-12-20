//! Wire metadata for HTTP/1.1. Hyper remains the message parser and encoder.
//! Observe only size lines and field blocks. Never search payload for delimiters.
use super::{latin1, HashMap};
use httparse::Status;
use hyper::HeaderMap;
use std::{
    io::{ErrorKind, Result},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{ready, Context, Poll},
};
use tokio::io::AsyncWrite;

const LIMIT: usize = 16 * 1024;
pub(super) type Fields = Arc<Mutex<Vec<u8>>>;

#[derive(Default)]
pub(super) struct Chunks {
    line: Vec<u8>,
    skip: u64,
}
impl Chunks {
    // Stop immediately after the zero-size line, before the trailer section.
    // Hyper checks the actual data terminators and all incoming field values.
    fn advance(&mut self, data: &mut &[u8]) -> Option<bool> {
        while !data.is_empty() {
            if self.skip != 0 {
                let n = self.skip.min(data.len() as u64);
                *data = &data[n as usize..];
                self.skip -= n;
                continue;
            }
            let (&b, rest) = data.split_first()?;
            *data = rest;
            if self.line.len() == LIMIT {
                return None;
            }
            self.line.push(b);
            if b != b'\n' {
                continue;
            }
            let Status::Complete((_, size)) = httparse::parse_chunk_size(&self.line).ok()? else {
                return None;
            };
            self.line.clear();
            if size == 0 {
                return Some(true);
            }
            self.skip = size.checked_add(2)?;
        }
        Some(false)
    }
}

fn verified(fields: &[httparse::Header<'_>], headers: &HeaderMap) -> Option<Vec<String>> {
    if fields.len() != headers.len() {
        return None;
    }
    let mut seen = HashMap::new();
    let mut raw = Vec::with_capacity(headers.len() * 2);
    for field in fields {
        let name = field.name.to_ascii_lowercase();
        let index = seen.entry(name.clone()).or_insert(0);
        let value = headers.get_all(&name).iter().nth(*index)?;
        if value.as_bytes() != field.value {
            return None;
        }
        *index += 1;
        raw.push(field.name.to_owned());
        raw.push(latin1(value.as_bytes()));
    }
    Some(raw)
}

#[derive(Default)]
pub(super) struct Request {
    pub(super) headers: Option<Vec<String>>,
    trailers: Fields,
}
impl Request {
    pub(super) fn complete(&self) -> bool {
        let data = self.trailers.lock().unwrap_or_else(|e| e.into_inner());
        data.as_slice() == b"\r\n" || data.ends_with(b"\r\n\r\n")
    }

    pub(super) fn trailers(&self, parsed: &HeaderMap) -> Option<Vec<String>> {
        let data = self.trailers.lock().unwrap_or_else(|e| e.into_inner());
        let mut fields = [httparse::EMPTY_HEADER; 100];
        let Status::Complete((_, fields)) = httparse::parse_headers(&data, &mut fields).ok()?
        else {
            return None;
        };
        verified(fields, parsed)
    }
}

#[derive(Default)]
pub(super) enum Capture {
    #[default]
    Start,
    Head(Vec<u8>),
    Fixed(u64),
    Body(Chunks, Fields),
    Tail(Fields),
    Disabled,
}

impl Capture {
    pub(super) fn feed(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            match self {
                Self::Start => *self = Self::Head(Vec::new()),
                Self::Head(head) => {
                    if head.len() + data.len() > LIMIT {
                        *self = Self::Disabled;
                    } else {
                        head.extend_from_slice(data);
                    }
                    return;
                }
                Self::Fixed(n) => {
                    let used = (*n).min(data.len() as u64);
                    data = &data[used as usize..];
                    *n -= used;
                    if *n == 0 {
                        *self = Self::Start;
                    }
                }
                Self::Body(chunks, fields) => match chunks.advance(&mut data) {
                    Some(true) => *self = Self::Tail(fields.clone()),
                    Some(false) => return,
                    None => *self = Self::Disabled,
                },
                Self::Tail(fields) => {
                    let mut buf = fields.lock().unwrap_or_else(|e| e.into_inner());
                    let mut next = None;
                    for (i, &b) in data.iter().enumerate() {
                        if buf.len() == LIMIT {
                            next = Some(Self::Disabled);
                            break;
                        }
                        buf.push(b);
                        if buf.as_slice() == b"\r\n" || buf.ends_with(b"\r\n\r\n") {
                            data = &data[i + 1..];
                            next = Some(Self::Start);
                            break;
                        }
                    }
                    drop(buf);
                    if let Some(state) = next {
                        *self = state;
                    } else {
                        return;
                    }
                }
                Self::Disabled => return,
            }
        }
    }

    pub(super) fn read(&mut self, data: &mut [u8], relaxed: bool) {
        self.feed(data);
        if !relaxed || !data.iter().copied().any(super::validation::extra) {
            return;
        }
        if let Self::Head(head) = self {
            if let Some(masked) = super::validation::mask(head) {
                let n = data.len().min(masked.len());
                let start = data.len() - n;
                data[start..].copy_from_slice(&masked[masked.len() - n..]);
            }
        }
    }
    pub(super) fn request(&mut self, headers: &HeaderMap, relaxed: bool) -> Option<Request> {
        let Self::Head(data) = std::mem::replace(self, Self::Disabled) else {
            return None;
        };
        let mut fields = [httparse::EMPTY_HEADER; 100];
        let mut parsed = httparse::Request::new(&mut fields);
        let masked = if relaxed {
            super::validation::mask(&data)
        } else {
            None
        };
        let wire = masked.as_deref().unwrap_or(&data);
        let Status::Complete(n) = parsed.parse(wire).ok()? else {
            return None;
        };
        let mut raw = verified(parsed.headers, headers);
        if let (Some(_), Some(raw)) = (&masked, &mut raw) {
            for (field, pair) in parsed.headers.iter().zip(raw.chunks_exact_mut(2)) {
                if field.value.is_empty() {
                    continue;
                }
                let offset = (field.value.as_ptr() as usize).checked_sub(wire.as_ptr() as usize)?;
                pair[1] = latin1(data.get(offset..offset + field.value.len())?);
            }
        }
        let request = Request {
            headers: raw,
            ..Request::default()
        };
        *self = if headers.contains_key(hyper::header::TRANSFER_ENCODING) {
            Self::Body(Chunks::default(), request.trailers.clone())
        } else if let Some(length) = headers.get(hyper::header::CONTENT_LENGTH) {
            Self::Fixed(length.to_str().ok()?.parse().ok()?)
        } else {
            Self::Start
        };
        self.feed(&data[n..]);
        Some(request)
    }
}

// Hyper's trailer encoder requires both a TE request and a Trailer declaration.
// Node also permits late addTrailers() on a chunked response. In that case
// insert validated lines between Hyper's zero-size line and its final CRLF.
#[derive(Default)]
pub(super) struct Output {
    active: Option<(Chunks, Fields)>,
    staged: Vec<u8>,
    offset: usize,
}
impl Output {
    pub(super) fn begin(&mut self, head: &[u8], trailers: Option<Fields>) {
        self.active = trailers.and_then(|fields| {
            let n = head.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
            if !head[..n]
                .split(|&b| b == b'\n')
                .any(|line| line.eq_ignore_ascii_case(b"transfer-encoding: chunked\r"))
            {
                return None;
            }
            Some((
                Chunks {
                    skip: n as u64,
                    ..Chunks::default()
                },
                fields,
            ))
        });
    }
    pub(super) fn drain<I: AsyncWrite + Unpin>(
        &mut self,
        io: &mut I,
        cx: &mut Context<'_>,
    ) -> Poll<Result<()>> {
        while self.offset < self.staged.len() {
            let n = ready!(Pin::new(&mut *io).poll_write(cx, &self.staged[self.offset..]))?;
            if n == 0 {
                return Poll::Ready(Err(ErrorKind::WriteZero.into()));
            }
            self.offset += n;
        }
        self.offset = 0;
        self.staged.clear();
        Poll::Ready(Ok(()))
    }
    pub(super) fn write<I: AsyncWrite + Unpin>(
        &mut self,
        io: &mut I,
        cx: &mut Context<'_>,
        src: &[u8],
    ) -> Poll<Result<usize>> {
        ready!(self.drain(io, cx))?;
        let Some((cursor, fields)) = &mut self.active else {
            return Pin::new(io).poll_write(cx, src);
        };
        let mut tail = fields.lock().unwrap_or_else(|e| e.into_inner());
        if tail.is_empty() {
            drop(tail);
            let n = ready!(Pin::new(io).poll_write(cx, src))?;
            if cursor.advance(&mut &src[..n]) != Some(false) {
                self.active = None;
            }
            return Poll::Ready(Ok(n));
        }
        // Once trailers are set, own one bounded write until fully flushed.
        // Report only Hyper's original byte count, even on short writes.
        let part = &src[..src.len().min(LIMIT)];
        let mut rest = part;
        let complete = cursor.advance(&mut rest).ok_or(ErrorKind::InvalidData)?;
        self.staged
            .extend_from_slice(&part[..part.len() - rest.len()]);
        if complete {
            self.staged.append(&mut tail);
            self.staged.extend_from_slice(rest);
        }
        drop(tail);
        if complete {
            self.active = None;
        }
        Poll::Ready(Ok(part.len()))
    }
}

#[cfg(test)]
mod tests;
